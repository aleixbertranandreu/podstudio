//! Unified Windows orchestrator with automatic KMDF upgrade & driverless BLE fallback.

use crate::{audio, ble, config, kmdf_bridge, smtc};
use podstudio_core::ble::OpenLidDetector;
use podstudio_core::{
    resolve_trial_start, unix_now, verify_license, AAPState, AppConfig, AudioStatus, BTDevice,
    BleProximityEvent, DaemonCommand, DriverStatus, Entitlements, StateSnapshot,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::broadcast;

fn now_ts() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", content = "payload", rename_all = "snake_case")]
pub enum PodStudioWinEvent {
    StateUpdated(Box<StateSnapshot>),
    OpenLidPopup(BleProximityEvent),
}

struct SharedWinState {
    cfg: AppConfig,
    driver_status: DriverStatus,
    devices: Vec<BTDevice>,
    active_mac: String,
    audio: AudioStatus,
    aap: AAPState,
    ble_proximity: Option<BleProximityEvent>,
    lid_detector: OpenLidDetector,
    paused_by_us: bool,
    prev_in_ear: Option<u8>,
}

pub struct WindowsPodStudioService {
    shared: Arc<Mutex<SharedWinState>>,
    events: broadcast::Sender<PodStudioWinEvent>,
}

impl WindowsPodStudioService {
    pub fn start() -> Arc<Self> {
        let kmdf_present = kmdf_bridge::is_kmdf_driver_present();
        let driver_status = if kmdf_present {
            DriverStatus::WindowsKmdfActive
        } else {
            DriverStatus::WindowsBleOnly
        };

        let mut cfg: AppConfig = config::load_config();
        let trial_start = resolve_trial_start(cfg.trial_started, &config::trial_marker_file(), unix_now());
        if cfg.trial_started != Some(trial_start) {
            cfg.trial_started = Some(trial_start);
            config::save_config(&cfg);
        }

        let (events, _) = broadcast::channel(64);
        let shared = Arc::new(Mutex::new(SharedWinState {
            cfg,
            driver_status,
            devices: Vec::new(),
            active_mac: String::new(),
            audio: audio::get_default_audio_status(),
            aap: AAPState::default(),
            ble_proximity: None,
            lid_detector: OpenLidDetector::new(-68, 8.0),
            paused_by_us: false,
            prev_in_ear: None,
        }));

        let svc = Arc::new(Self { shared, events });
        let svc_ble = svc.clone();
        let _ = ble::start_ble_watcher(move |ev| {
            svc_ble.on_ble_event(ev);
        });
        svc
    }

    pub fn subscribe(&self) -> broadcast::Receiver<PodStudioWinEvent> {
        self.events.subscribe()
    }

    fn on_ble_event(&self, ev: BleProximityEvent) {
        let mut do_pause = false;
        let mut do_resume = false;
        let should_popup = {
            let mut s = self.shared.lock().unwrap();
            if !s.aap.aap_connected {
                s.aap.left = ev.left.clone();
                s.aap.right = ev.right.clone();
                s.aap.case = ev.case_bat.clone();
            }
            if s.cfg.auto_pause {
                let count = (ev.left_in_ear as u8) + (ev.right_in_ear as u8);
                if let Some(prev) = s.prev_in_ear {
                    if count < prev {
                        do_pause = true;
                    } else if count > prev && s.paused_by_us {
                        do_resume = true;
                        s.paused_by_us = false;
                    }
                }
                s.prev_in_ear = Some(count);
            }
            let trigger = s.cfg.ble_open_lid_popup && s.lid_detector.observe(&ev);
            s.ble_proximity = Some(ev.clone());
            trigger
        };

        if do_pause && smtc::pause_active_media() {
            self.shared.lock().unwrap().paused_by_us = true;
        }
        if do_resume {
            let _ = smtc::resume_active_media();
        }
        if should_popup {
            let _ = self.events.send(PodStudioWinEvent::OpenLidPopup(ev));
        }
        let _ = self
            .events
            .send(PodStudioWinEvent::StateUpdated(Box::new(self.snapshot())));
    }

    /// Applies `change` to the config and persists it.
    fn update_config(&self, change: impl FnOnce(&mut AppConfig)) {
        let mut s = self.shared.lock().unwrap();
        change(&mut s.cfg);
        config::save_config(&s.cfg);
    }

    pub fn snapshot(&self) -> StateSnapshot {
        let s = self.shared.lock().unwrap();
        let dev = s.devices.first().cloned();
        StateSnapshot {
            timestamp: now_ts(),
            platform: "windows".into(),
            driver_status: s.driver_status,
            entitlements: Entitlements::evaluate(&s.cfg.license_key, s.cfg.trial_started, unix_now()),
            config: s.cfg.clone(),
            devices: s.devices.clone(),
            active_mac: s.active_mac.clone(),
            device: dev,
            audio: s.audio.clone(),
            aap: s.aap.clone(),
            ble_proximity: s.ble_proximity.clone(),
            packet_log: Vec::new(),
        }
    }

    pub async fn execute(&self, cmd: DaemonCommand) -> Value {
        match cmd {
            DaemonCommand::GetState => json!({ "ok": true, "state": self.snapshot() }),
            DaemonCommand::SetVolume { value } => {
                let ok = audio::set_master_volume(value);
                if ok {
                    self.shared.lock().unwrap().audio.volume_pct = value.min(100);
                }
                json!({ "ok": ok, "state": self.snapshot() })
            }
            DaemonCommand::ToggleMute => {
                let ok = audio::toggle_master_mute();
                self.shared.lock().unwrap().audio = audio::get_default_audio_status();
                json!({ "ok": ok, "state": self.snapshot() })
            }
            DaemonCommand::SetTheme { theme } => {
                self.update_config(|cfg| cfg.theme = theme);
                json!({ "ok": true, "state": self.snapshot() })
            }
            DaemonCommand::SetAutoPause { enabled } => {
                self.update_config(|cfg| cfg.auto_pause = enabled);
                json!({ "ok": true, "state": self.snapshot() })
            }
            DaemonCommand::SetNotifications { enabled } => {
                self.update_config(|cfg| cfg.notifications = enabled);
                json!({ "ok": true, "state": self.snapshot() })
            }
            DaemonCommand::SetBleOpenLidPopup { enabled } => {
                self.update_config(|cfg| cfg.ble_open_lid_popup = enabled);
                json!({ "ok": true, "state": self.snapshot() })
            }
            DaemonCommand::SetLicenseKey { key } => {
                let key: String = key.chars().filter(|c| !c.is_whitespace()).collect();
                let message = if key.is_empty() {
                    "License removed".to_string()
                } else {
                    match verify_license(&key) {
                        Ok(lic) => format!("PodStudio Pro is now active. Thanks, {}!", lic.name),
                        Err(e) => {
                            return json!({ "ok": false, "error": e.to_string(), "state": self.snapshot() })
                        }
                    }
                };
                self.update_config(|cfg| cfg.license_key = key);
                let _ = self
                    .events
                    .send(PodStudioWinEvent::StateUpdated(Box::new(self.snapshot())));
                json!({ "ok": true, "message": message, "state": self.snapshot() })
            }
            _ => json!({
                "ok": false,
                "error": "Install the PodStudio KMDF L2CAP driver to send AAP write commands on Windows",
                "state": self.snapshot()
            }),
        }
    }
}
