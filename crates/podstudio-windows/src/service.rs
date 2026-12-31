//! Windows service (beta): battery and ear detection from Bluetooth broadcasts,
//! plus volume and media keys. No driver is involved.
//!
//! Noise control and the settings stored in the headphones need an L2CAP
//! channel, which Windows only opens for kernel drivers. See
//! `drivers/windows-kmdf` for the experimental one; nothing here uses it yet.

use crate::{audio, ble, config, devices, smtc};
use podstudio_core::ble::OpenLidDetector;
use podstudio_core::{
    AAPState, AppConfig, AudioStatus, BTDevice, BleProximityEvent, DaemonCommand,
    DriverStatus, Failure, PlatformFeatures, Reading, StateSnapshot, BROADCAST_MIN_RSSI,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::broadcast;

/// How often paired devices and the volume are read again.
const POLL_INTERVAL: Duration = Duration::from_secs(3);

/// A level heard longer ago than this is shown as old.
const FRESH_SECS: f64 = 150.0;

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
    devices: Vec<BTDevice>,
    audio: AudioStatus,
    /// Last battery seen per device: left, right, case.
    battery: HashMap<String, [Reading; 3]>,
    lid_detector: OpenLidDetector,
    paused_by_us: bool,
    prev_in_ear: Option<u8>,
}

impl SharedWinState {
    /// The selected headphones, or the connected ones, or the first.
    fn active(&self) -> Option<&BTDevice> {
        self.devices
            .iter()
            .find(|d| d.mac == self.cfg.preferred_mac)
            .or_else(|| self.devices.iter().find(|d| d.connected))
            .or_else(|| self.devices.first())
    }
}

enum Media {
    Pause,
    Resume,
}

pub struct WindowsPodStudioService {
    shared: Arc<Mutex<SharedWinState>>,
    events: broadcast::Sender<PodStudioWinEvent>,
}

impl WindowsPodStudioService {
    fn build(cfg: AppConfig) -> Arc<Self> {
        let (events, _) = broadcast::channel(64);
        Arc::new(Self {
            shared: Arc::new(Mutex::new(SharedWinState {
                cfg,
                devices: Vec::new(),
                audio: AudioStatus::default(),
                battery: HashMap::new(),
                lid_detector: OpenLidDetector::new(BROADCAST_MIN_RSSI, 8.0),
                paused_by_us: false,
                prev_in_ear: None,
            })),
            events,
        })
    }

    pub fn start() -> Arc<Self> {
        let svc = Self::build(config::load_config());
        let on_broadcast = svc.clone();
        let _ = ble::start_ble_watcher(move |ev| on_broadcast.on_ble_event(ev));
        let poll = svc.clone();
        std::thread::spawn(move || loop {
            poll.refresh();
            std::thread::sleep(POLL_INTERVAL);
        });
        svc
    }

    pub fn subscribe(&self) -> broadcast::Receiver<PodStudioWinEvent> {
        self.events.subscribe()
    }

    fn publish(&self) {
        let _ = self
            .events
            .send(PodStudioWinEvent::StateUpdated(Box::new(self.snapshot())));
    }

    fn refresh(&self) {
        let found = devices::list_paired_devices();
        let audio = audio::get_default_audio_status();
        {
            let mut s = self.shared.lock().unwrap();
            // Keep the last list when Bluetooth can't answer right now.
            let found = found.unwrap_or_else(|_| s.devices.clone());
            let key = |list: &[BTDevice]| -> Vec<(String, String, bool)> {
                list.iter()
                    .map(|d| (d.mac.clone(), d.name.clone(), d.connected))
                    .collect()
            };
            if key(&found) == key(&s.devices) && audio == s.audio {
                return;
            }
            s.devices = found;
            s.audio = audio;
            if !s.active().is_some_and(|d| d.connected) {
                s.prev_in_ear = None;
                s.paused_by_us = false;
            }
        }
        self.publish();
    }

    fn on_ble_event(&self, mut ev: BleProximityEvent) {
        let (changed, popup, media) = {
            let mut s = self.shared.lock().unwrap();
            // Anyone's headphones broadcast like this: only accept this user's models.
            let owner = s
                .active()
                .filter(|d| d.matches_broadcast(&ev))
                .or_else(|| s.devices.iter().find(|d| d.matches_broadcast(&ev)))
                .cloned();
            let Some(dev) = owner else { return };

            let mut changed = false;
            let known = s.battery.entry(dev.mac.clone()).or_default();
            for (reading, new) in known.iter_mut().zip([&ev.left, &ev.right, &ev.case_bat]) {
                changed |= reading.take(new, false, now_ts());
            }

            let mut media = None;
            if dev.connected && s.cfg.auto_pause {
                let count = ev.left_in_ear as u8 + ev.right_in_ear as u8;
                match s.prev_in_ear.replace(count) {
                    Some(prev) if count < prev => media = Some(Media::Pause),
                    Some(prev) if count > prev && s.paused_by_us => {
                        s.paused_by_us = false;
                        media = Some(Media::Resume);
                    }
                    _ => {}
                }
            }

            ev.address = dev.mac;
            let opened = s.lid_detector.observe(&ev);
            let popup = opened && s.cfg.ble_open_lid_popup && !dev.connected;
            (changed, popup, media)
        };

        match media {
            Some(Media::Pause) if smtc::pause_active_media() => {
                self.shared.lock().unwrap().paused_by_us = true;
            }
            Some(Media::Resume) => {
                smtc::resume_active_media();
            }
            _ => {}
        }
        if popup {
            let _ = self.events.send(PodStudioWinEvent::OpenLidPopup(ev));
        }
        if changed {
            self.publish();
        }
    }

    pub fn snapshot(&self) -> StateSnapshot {
        let s = self.shared.lock().unwrap();
        let device = s.active().cloned();
        let mut aap = AAPState::default();
        if let Some(dev) = &device {
            let [left, right, case] = s.battery.get(&dev.mac).cloned().unwrap_or_default();
            let now = now_ts();
            let live = |r: Reading| {
                if dev.connected && now - r.ts < FRESH_SECS {
                    r.info
                } else {
                    r.as_cached().unwrap_or_default()
                }
            };
            (aap.left, aap.right, aap.case) = (live(left), live(right), live(case));
        }
        StateSnapshot {
            timestamp: now_ts(),
            platform: "windows".into(),
            driver_status: DriverStatus::WindowsBleOnly,
            features: PlatformFeatures {
                nearby: true,
                beta: true,
                ..Default::default()
            },
            config: s.cfg.clone(),
            devices: s.devices.clone(),
            active_mac: device.as_ref().map(|d| d.mac.clone()).unwrap_or_default(),
            device,
            audio: s.audio.clone(),
            aap,
            ble_proximity: None,
            packet_log: Vec::new(),
        }
    }

    fn reply(&self, result: Result<(), Failure>) -> Value {
        let mut out = match result {
            Ok(()) => json!({ "ok": true }),
            Err(f) => f.to_json(),
        };
        out["state"] = json!(self.snapshot());
        out
    }

    fn update_config(&self, change: impl FnOnce(&mut AppConfig)) -> Value {
        {
            let mut s = self.shared.lock().unwrap();
            change(&mut s.cfg);
            config::save_config(&s.cfg);
        }
        self.publish();
        self.reply(Ok(()))
    }

    pub async fn execute(&self, cmd: DaemonCommand) -> Value {
        match cmd {
            DaemonCommand::GetState | DaemonCommand::Refresh => self.reply(Ok(())),
            DaemonCommand::SelectDevice { mac } => {
                self.shared.lock().unwrap().prev_in_ear = None;
                self.update_config(|cfg| cfg.preferred_mac = mac.to_ascii_uppercase())
            }
            DaemonCommand::SetVolume { value } => {
                let ok = audio::set_master_volume(value);
                if ok {
                    self.shared.lock().unwrap().audio.volume_pct = value.min(100);
                }
                self.reply(ok.then_some(()).ok_or(Failure::AudioFailed))
            }
            DaemonCommand::ToggleMute => {
                let ok = audio::toggle_master_mute();
                if ok {
                    let mut s = self.shared.lock().unwrap();
                    s.audio.muted = !s.audio.muted;
                }
                self.reply(ok.then_some(()).ok_or(Failure::AudioFailed))
            }
            DaemonCommand::SetTheme { theme } => self.update_config(|cfg| cfg.theme = theme),
            DaemonCommand::SetPauseOnMic { enabled } => {
                self.update_config(|cfg| cfg.pause_on_mic = enabled)
            }
            DaemonCommand::SetAutoPause { enabled } => {
                self.update_config(|cfg| cfg.auto_pause = enabled)
            }
            DaemonCommand::SetBleOpenLidPopup { enabled } => {
                self.update_config(|cfg| cfg.ble_open_lid_popup = enabled)
            }
            DaemonCommand::SetCheckUpdates { enabled } => {
                self.update_config(|cfg| cfg.check_updates = enabled)
            }
            _ => self.reply(Err(Failure::Unsupported)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use podstudio_core::{BatteryInfo, FormFactor};

    fn service(connected: bool) -> Arc<WindowsPodStudioService> {
        let svc = WindowsPodStudioService::build(AppConfig::default());
        let mut dev = BTDevice {
            mac: "AA:BB:CC:DD:EE:03".into(),
            name: "Renamed".into(),
            product_id: "0x2027".into(),
            connected,
            ..Default::default()
        };
        dev.hydrate_capabilities();
        svc.shared.lock().unwrap().devices = vec![dev];
        svc
    }

    fn broadcast(model: &str) -> BleProximityEvent {
        BleProximityEvent {
            address: "5A:11:22:33:44:55".into(),
            product_id: 0x2027,
            model_name: model.into(),
            asset_key: String::new(),
            form_factor: FormFactor::InEarPro,
            rssi: -50,
            left: BatteryInfo::from_ble_nibble(9, false),
            right: BatteryInfo::from_ble_nibble(8, false),
            case_bat: BatteryInfo::from_ble_nibble(7, false),
            lid_open: true,
            lid_counter: 1,
            left_in_ear: true,
            right_in_ear: true,
            timestamp: 100.0,
            ..Default::default()
        }
    }

    #[test]
    fn shows_battery_of_paired_headphones() {
        let svc = service(true);
        svc.on_ble_event(broadcast("AirPods Pro 3"));
        let snap = svc.snapshot();
        assert_eq!(snap.device.unwrap().model_name, "AirPods Pro 3");
        assert_eq!(snap.aap.left.level, Some(90));
        assert!(!snap.features.controls);
    }

    #[test]
    fn ignores_strangers() {
        let svc = service(true);
        svc.on_ble_event(broadcast("AirPods Max"));
        assert_eq!(svc.snapshot().aap.left.level, None);
        assert_eq!(svc.shared.lock().unwrap().prev_in_ear, None);
    }

    #[test]
    fn popup_only_while_disconnected() {
        for connected in [true, false] {
            let svc = service(connected);
            let mut rx = svc.subscribe();
            svc.on_ble_event(broadcast("AirPods Pro 3"));
            let popup = std::iter::from_fn(|| rx.try_recv().ok())
                .any(|e| matches!(e, PodStudioWinEvent::OpenLidPopup(_)));
            assert_eq!(popup, !connected);
        }
    }
}
