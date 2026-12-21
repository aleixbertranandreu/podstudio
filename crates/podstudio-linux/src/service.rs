//! Unified async orchestrator for PodStudio on Linux.
//!
//! Combines zero-polling BlueZ D-Bus signals, Apple Continuity BLE `0x004C` proximity
//! detection, native L2CAP `PSM 0x1001` AAP transport, PipeWire audio control, MPRIS2
//! auto-pause/resume, Unix socket IPC (for `podstudio-cli` / Waybar), and live broadcast events.

use crate::audio;
use crate::bluez::{self, BluezSignal};
use crate::config;
use crate::l2cap::L2capAapClient;
use crate::mpris;
use podstudio_core::ble::OpenLidDetector;
use podstudio_core::{
    listening_mode_name, AAPState, AppConfig, AudioStatus, BTDevice, BleProximityEvent,
    resolve_trial_start, unix_now, verify_license, CachedBattery, DaemonCommand, DriverStatus,
    Entitlements, FeatureGate, StateSnapshot,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;
use tokio::sync::broadcast;

fn now_ts() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MicTestProgress {
    pub phase: String, // "recording" | "playing" | "done" | "error"
    pub level: f32,
    pub progress: f32,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", content = "payload", rename_all = "snake_case")]
pub enum PodStudioEvent {
    StateUpdated(Box<StateSnapshot>),
    OpenLidPopup(BleProximityEvent),
    MicTest(MicTestProgress),
    TogglePopover,
}

struct SharedState {
    cfg: AppConfig,
    devices: Vec<BTDevice>,
    active_mac: String,
    audio: AudioStatus,
    aap_state: AAPState,
    ble_proximity: Option<BleProximityEvent>,
    lid_detector: OpenLidDetector,
    prev_in_ear_count: Option<u8>,
    paused_players: Vec<String>,
    prev_connected: bool,
    warned_low_bat: bool,
}

pub struct LinuxPodStudioService {
    shared: Arc<Mutex<SharedState>>,
    aap: Mutex<L2capAapClient>,
    events: broadcast::Sender<PodStudioEvent>,
    stop: Arc<AtomicBool>,
    rt_handle: tokio::runtime::Handle,
}

impl LinuxPodStudioService {
    pub fn start(rt_handle: tokio::runtime::Handle) -> Arc<Self> {
        let mut cfg = config::load_config();
        let trial_start = resolve_trial_start(cfg.trial_started, &config::trial_marker_file(), unix_now());
        if cfg.trial_started != Some(trial_start) {
            cfg.trial_started = Some(trial_start);
            config::save_config(&cfg);
        }
        let active_mac = cfg.preferred_mac.clone();
        let (events, _) = broadcast::channel(128);

        let shared = Arc::new(Mutex::new(SharedState {
            cfg,
            devices: Vec::new(),
            active_mac,
            audio: AudioStatus::default(),
            aap_state: AAPState::default(),
            ble_proximity: None,
            lid_detector: OpenLidDetector::new(-68, 8.0),
            prev_in_ear_count: None,
            paused_players: Vec::new(),
            prev_connected: false,
            warned_low_bat: false,
        }));

        let dummy = Arc::new(|_| {});
        let svc = Arc::new(Self {
            shared,
            aap: Mutex::new(L2capAapClient::new(dummy)),
            events,
            stop: Arc::new(AtomicBool::new(false)),
            rt_handle: rt_handle.clone(),
        });

        let weak = Arc::downgrade(&svc);
        let on_change = Arc::new(move |st: AAPState| {
            if let Some(s) = weak.upgrade() {
                s.on_aap_state(st);
            }
        });
        *svc.aap.lock().unwrap() = L2capAapClient::new(on_change);

        // Spawn BlueZ 0ms D-Bus signal watcher (Connected/Paired + BLE 0x004C)
        let svc_sig = svc.clone();
        rt_handle.spawn(async move {
            svc_sig.refresh().await;
            let svc_inner = svc_sig.clone();
            bluez::watch_bluez_signals(move |sig| match sig {
                BluezSignal::DeviceStateChanged => {
                    let me = svc_inner.clone();
                    svc_inner.rt_handle.spawn(async move {
                        me.refresh().await;
                    });
                }
                BluezSignal::BleProximity(ev) => {
                    svc_inner.on_ble_proximity(ev);
                }
            })
            .await;
        });

        // Low-frequency audio-status heartbeat (keeps volume/sink synced if user adjusts OS mixer)
        let svc_hb = svc.clone();
        rt_handle.spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(4));
            loop {
                interval.tick().await;
                if svc_hb.stop.load(Ordering::Relaxed) {
                    break;
                }
                svc_hb.refresh_audio_only().await;
            }
        });

        // Unix IPC socket listener for `podstudio-cli` and Waybar
        let svc_ipc = svc.clone();
        rt_handle.spawn(async move {
            svc_ipc.serve_ipc().await;
        });

        svc
    }

    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.aap.lock().unwrap().stop();
        let _ = fs::remove_file(config::sock_file());
    }

    pub fn subscribe(&self) -> broadcast::Receiver<PodStudioEvent> {
        self.events.subscribe()
    }

    fn pick_device<'a>(devices: &'a [BTDevice], active_mac: &str) -> Option<&'a BTDevice> {
        if !active_mac.is_empty() {
            if let Some(d) = devices
                .iter()
                .find(|d| d.mac.eq_ignore_ascii_case(active_mac))
            {
                return Some(d);
            }
        }
        devices
            .iter()
            .find(|d| d.connected && d.is_apple())
            .or_else(|| devices.iter().find(|d| d.is_apple()))
            .or_else(|| devices.first())
    }

    fn entitlements(&self) -> Entitlements {
        let s = self.shared.lock().unwrap();
        Entitlements::evaluate(&s.cfg.license_key, s.cfg.trial_started, unix_now())
    }

    pub fn snapshot(&self) -> StateSnapshot {
        let log = self.aap.lock().unwrap().packet_log();
        let s = self.shared.lock().unwrap();
        let dev = Self::pick_device(&s.devices, &s.active_mac).cloned();
        let entitlements = Entitlements::evaluate(&s.cfg.license_key, s.cfg.trial_started, unix_now());

        let mut aap_st = s.aap_state.clone();
        // Hydrate cached case battery transparently when lid is closed
        if let Some(ref d) = dev {
            if !aap_st.case.available {
                if let Some(cached) = s.cfg.case_battery_cache.get(&d.mac) {
                    aap_st.case.level = Some(cached.level);
                    aap_st.case.cached = true;
                }
            }
        }

        StateSnapshot {
            timestamp: now_ts(),
            platform: "linux".into(),
            driver_status: DriverStatus::NativeLinuxL2cap,
            entitlements,
            config: s.cfg.clone(),
            active_mac: dev.as_ref().map(|d| d.mac.clone()).unwrap_or_default(),
            device: dev,
            devices: s.devices.clone(),
            audio: s.audio.clone(),
            aap: aap_st,
            ble_proximity: s.ble_proximity.clone(),
            packet_log: log.into_iter().rev().take(35).rev().collect(),
        }
    }

    fn publish_state(&self) {
        let snap = self.snapshot();
        let dir = config::runtime_dir();
        if fs::create_dir_all(&dir).is_ok() {
            if let Ok(json_str) = serde_json::to_string(&snap) {
                let target = config::state_file();
                let tmp = target.with_extension("json.tmp");
                if fs::write(&tmp, json_str).is_ok() {
                    let _ = fs::rename(&tmp, &target);
                }
            }
        }
        let _ = self
            .events
            .send(PodStudioEvent::StateUpdated(Box::new(snap)));
    }

    fn on_ble_proximity(&self, ev: BleProximityEvent) {
        let should_popup = {
            let mut s = self.shared.lock().unwrap();
            // Cache BLE case battery for matching paired device
            if let Some(case_lvl) = ev.case_bat.level {
                let target_mac = Self::pick_device(&s.devices, &s.active_mac)
                    .map(|d| d.mac.clone())
                    .unwrap_or_else(|| ev.address.clone());
                s.cfg.case_battery_cache.insert(
                    target_mac,
                    CachedBattery {
                        level: case_lvl,
                        ts: ev.timestamp,
                    },
                );
                config::save_config(&s.cfg);
            }
            let trigger = s.cfg.ble_open_lid_popup && s.lid_detector.observe(&ev);
            s.ble_proximity = Some(ev.clone());
            trigger
        };

        if should_popup {
            let _ = self.events.send(PodStudioEvent::OpenLidPopup(ev));
        }
        self.publish_state();
    }

    fn on_aap_state(&self, st: AAPState) {
        let mut to_pause = false;
        let mut to_resume: Vec<String> = Vec::new();
        let mut notify_low: Option<(String, u8)> = None;

        {
            let mut s = self.shared.lock().unwrap();
            let active_dev = Self::pick_device(&s.devices, &s.active_mac).cloned();

            if let (Some(dev), true, Some(lvl)) = (&active_dev, st.case.available, st.case.level) {
                let ts = now_ts();
                let need_save = match s.cfg.case_battery_cache.get(&dev.mac) {
                    Some(prev) => prev.level != lvl || (ts - prev.ts) > 60.0,
                    None => true,
                };
                if need_save {
                    s.cfg
                        .case_battery_cache
                        .insert(dev.mac.clone(), CachedBattery { level: lvl, ts });
                    config::save_config(&s.cfg);
                }
            }

            let prev_count = s.prev_in_ear_count;
            if s.cfg.auto_pause && st.ear_data_received {
                let now_count = st.in_ear_count();
                if let Some(prev) = prev_count {
                    if now_count < prev {
                        to_pause = true;
                    } else if now_count > prev && !s.paused_players.is_empty() {
                        to_resume = std::mem::take(&mut s.paused_players);
                    }
                }
                s.prev_in_ear_count = Some(now_count);
            }

            let threshold = s.cfg.low_battery_warn;
            if s.cfg.notifications {
                if let Some(min_b) = st.min_bud_battery() {
                    if min_b <= threshold
                        && !s.warned_low_bat
                        && !(st.left.charging && st.right.charging)
                    {
                        s.warned_low_bat = true;
                        let name = active_dev
                            .as_ref()
                            .map(|d| d.display_name())
                            .unwrap_or_else(|| "AirPods".into());
                        notify_low = Some((name, min_b));
                    } else if min_b > threshold.saturating_add(5) {
                        s.warned_low_bat = false;
                    }
                }
            }

            s.aap_state = st;
        }

        if to_pause {
            let shared = self.shared.clone();
            self.rt_handle.spawn(async move {
                let playing = mpris::get_playing_players().await;
                if !playing.is_empty() {
                    mpris::pause_players(&playing).await;
                    shared.lock().unwrap().paused_players = playing;
                }
            });
        }
        if !to_resume.is_empty() {
            self.rt_handle.spawn(async move {
                mpris::resume_players(&to_resume).await;
            });
        }
        if let Some((name, min_b)) = notify_low {
            self.rt_handle.spawn(async move {
                mpris::notify(&name, &format!("Low battery: {min_b}% remaining")).await;
            });
        }

        self.publish_state();
    }

    pub async fn refresh(&self) {
        let devs = bluez::list_paired_devices().await;
        let dev_opt = {
            let mut s = self.shared.lock().unwrap();
            s.devices = devs;
            Self::pick_device(&s.devices, &s.active_mac).cloned()
        };

        if let Some(dev) = dev_opt {
            if dev.connected {
                let mac_clone = dev.mac.clone();
                let au = tokio::task::spawn_blocking(move || audio::get_audio_status(&mac_clone))
                    .await
                    .unwrap_or_default();
                let want_notify = {
                    let mut s = self.shared.lock().unwrap();
                    let newly = !s.prev_connected;
                    s.prev_connected = true;
                    if newly {
                        s.warned_low_bat = false;
                    }
                    s.audio = au.clone();
                    newly && s.cfg.notifications
                };

                {
                    let mut aap = self.aap.lock().unwrap();
                    if aap.mac() != Some(dev.mac.as_str()) {
                        aap.start(&dev.mac, dev.capabilities.requires_off_mode_unlock);
                    }
                }
                self.publish_state();
                if want_notify {
                    let title = dev.display_name();
                    let body = format!("Connected · {}", au.codec_label());
                    self.rt_handle.spawn(async move {
                        mpris::notify(&title, &body).await;
                    });
                }
                return;
            }
        }

        // Disconnected
        {
            let mut aap = self.aap.lock().unwrap();
            if aap.mac().is_some() {
                aap.stop();
            }
        }
        let autoswitch = tokio::task::spawn_blocking(audio::get_autoswitch_headset)
            .await
            .unwrap_or(false);
        {
            let mut s = self.shared.lock().unwrap();
            s.prev_connected = false;
            s.prev_in_ear_count = None;
            s.paused_players.clear();
            s.audio = AudioStatus {
                autoswitch_headset: autoswitch,
                ..Default::default()
            };
            s.aap_state = AAPState::default();
        }
        self.publish_state();
    }

    async fn refresh_audio_only(&self) {
        let dev_opt = {
            let s = self.shared.lock().unwrap();
            Self::pick_device(&s.devices, &s.active_mac).cloned()
        };
        let Some(dev) = dev_opt else { return };
        if !dev.connected {
            return;
        }
        let mac = dev.mac.clone();
        let au = tokio::task::spawn_blocking(move || audio::get_audio_status(&mac))
            .await
            .unwrap_or_default();
        let changed = {
            let mut s = self.shared.lock().unwrap();
            let diff = s.audio.volume_pct != au.volume_pct
                || s.audio.muted != au.muted
                || s.audio.active_profile != au.active_profile
                || s.audio.is_default_sink != au.is_default_sink
                || s.audio.mic_muted != au.mic_muted;
            s.audio = au;
            diff
        };
        if changed {
            self.publish_state();
        }
    }

    pub async fn execute(&self, cmd: DaemonCommand) -> Value {
        let (dev_opt, audio_now) = {
            let s = self.shared.lock().unwrap();
            (
                Self::pick_device(&s.devices, &s.active_mac).cloned(),
                s.audio.clone(),
            )
        };

        match cmd {
            DaemonCommand::GetState => json!({ "ok": true, "state": self.snapshot() }),
            DaemonCommand::Refresh => {
                self.refresh().await;
                json!({ "ok": true, "state": self.snapshot() })
            }
            DaemonCommand::SelectDevice { mac } => {
                let up = mac.to_ascii_uppercase();
                {
                    let mut s = self.shared.lock().unwrap();
                    s.active_mac = up.clone();
                    s.cfg.preferred_mac = up;
                    s.prev_in_ear_count = None;
                    s.paused_players.clear();
                    config::save_config(&s.cfg);
                }
                self.aap.lock().unwrap().stop();
                self.refresh().await;
                json!({ "ok": true, "state": self.snapshot() })
            }
            DaemonCommand::Connect { mac } => {
                let target = mac
                    .or_else(|| dev_opt.as_ref().map(|d| d.mac.clone()))
                    .unwrap_or_default();
                if target.is_empty() {
                    return json!({ "ok": false, "error": "No Bluetooth device available" });
                }
                match bluez::connect_device(&target).await {
                    Ok(()) => {
                        let m = target.clone();
                        let _ = tokio::task::spawn_blocking(move || {
                            let au = audio::get_audio_status(&m);
                            if !au.sink_name.is_empty() {
                                audio::set_default_sink(&au.sink_name);
                            }
                        })
                        .await;
                        self.refresh().await;
                        json!({ "ok": true, "state": self.snapshot() })
                    }
                    Err(e) => json!({ "ok": false, "error": e }),
                }
            }
            DaemonCommand::Disconnect { mac } => {
                let target = mac
                    .or_else(|| dev_opt.as_ref().map(|d| d.mac.clone()))
                    .unwrap_or_default();
                if !target.is_empty() {
                    self.aap.lock().unwrap().stop();
                    let _ = bluez::disconnect_device(&target).await;
                    self.refresh().await;
                }
                json!({ "ok": true, "state": self.snapshot() })
            }
            DaemonCommand::SetMode { mode } => {
                let ok = self.aap.lock().unwrap().set_listening_mode(mode);
                json!({ "ok": ok, "state": self.snapshot() })
            }
            DaemonCommand::CycleMode => {
                let nxt = self.aap.lock().unwrap().cycle_listening_mode();
                if let (Some(m), Some(dev)) = (nxt, &dev_opt) {
                    let notif = self.shared.lock().unwrap().cfg.notifications;
                    if notif {
                        let title = dev.display_name();
                        let mode_name = listening_mode_name(m).to_string();
                        self.rt_handle.spawn(async move {
                            mpris::notify(&title, &mode_name).await;
                        });
                    }
                }
                json!({ "ok": nxt.is_some(), "mode": nxt, "state": self.snapshot() })
            }
            DaemonCommand::SetModeConfigs { mask } => {
                let ok = self.aap.lock().unwrap().set_listening_mode_configs(mask);
                json!({ "ok": ok, "state": self.snapshot() })
            }
            DaemonCommand::SetAdaptiveStrength { value } => {
                let ok = self.aap.lock().unwrap().set_auto_anc_strength(value);
                json!({ "ok": ok, "state": self.snapshot() })
            }
            DaemonCommand::SetChimeVolume { value } => {
                let ok = self.aap.lock().unwrap().set_chime_volume(value);
                json!({ "ok": ok, "state": self.snapshot() })
            }
            DaemonCommand::SetConversation { enabled } => {
                let ok = self.aap.lock().unwrap().set_conversation_detect(enabled);
                json!({ "ok": ok, "state": self.snapshot() })
            }
            DaemonCommand::SetAdaptiveVolume { enabled } => {
                let ok = self.aap.lock().unwrap().set_adaptive_volume(enabled);
                json!({ "ok": ok, "state": self.snapshot() })
            }
            DaemonCommand::SetOneBudAnc { enabled } => {
                let ok = self.aap.lock().unwrap().set_one_bud_anc(enabled);
                json!({ "ok": ok, "state": self.snapshot() })
            }
            DaemonCommand::SetLoudSoundReduction { enabled } => {
                let ok = self.aap.lock().unwrap().set_loud_sound_reduction(enabled);
                json!({ "ok": ok, "state": self.snapshot() })
            }
            DaemonCommand::SetHeadGestures { enabled } => {
                let ok = self.aap.lock().unwrap().set_head_gestures(enabled);
                json!({ "ok": ok, "state": self.snapshot() })
            }
            DaemonCommand::SetMicMode { mode } => {
                let ok = self.aap.lock().unwrap().set_mic_mode(mode);
                json!({ "ok": ok, "state": self.snapshot() })
            }
            DaemonCommand::SetStemAction { side, stem_action } => {
                let ok = self.aap.lock().unwrap().set_stem_action(&side, stem_action);
                json!({ "ok": ok, "state": self.snapshot() })
            }
            DaemonCommand::SetCrownDirection { direction } => {
                let ok = self.aap.lock().unwrap().set_crown_direction(direction);
                json!({ "ok": ok, "state": self.snapshot() })
            }
            DaemonCommand::RenameDevice { name } => {
                let ok = self.aap.lock().unwrap().rename_device(&name);
                json!({ "ok": ok, "state": self.snapshot() })
            }
            DaemonCommand::SetHeadTracking { enabled } => {
                if enabled {
                    if let Err(e) = self.entitlements().require(FeatureGate::HeadTrackingImu) {
                        return json!({ "ok": false, "error": e, "state": self.snapshot() });
                    }
                }
                let ok = self.aap.lock().unwrap().set_head_tracking(enabled);
                json!({ "ok": ok, "state": self.snapshot() })
            }
            DaemonCommand::SetOpenTrack { enabled, target } => {
                if enabled {
                    if let Err(e) = self.entitlements().require(FeatureGate::OpenTrackBridge) {
                        return json!({ "ok": false, "error": e, "state": self.snapshot() });
                    }
                }
                if let Some(ref t) = target {
                    let mut s = self.shared.lock().unwrap();
                    s.cfg.opentrack_target = t.clone();
                    config::save_config(&s.cfg);
                }
                let ok = self
                    .aap
                    .lock()
                    .unwrap()
                    .set_opentrack(enabled, target.as_deref());
                json!({ "ok": ok, "state": self.snapshot() })
            }
            DaemonCommand::SetCustomTransparency { config: ct } => {
                if let Err(e) = self.entitlements().require(FeatureGate::CustomTransparency) {
                    return json!({ "ok": false, "error": e, "state": self.snapshot() });
                }
                let ok = self.aap.lock().unwrap().set_custom_transparency(ct);
                json!({ "ok": ok, "state": self.snapshot() })
            }
            DaemonCommand::SetEq { config: eq } => {
                if eq.enabled {
                    if let Err(e) = self.entitlements().require(FeatureGate::CustomEqStudio) {
                        return json!({ "ok": false, "error": e, "state": self.snapshot() });
                    }
                }
                let eq_clone = eq.clone();
                let ok = tokio::task::spawn_blocking(move || audio::sync_pipewire_eq(&eq_clone))
                    .await
                    .unwrap_or(false);
                {
                    let mut s = self.shared.lock().unwrap();
                    s.cfg.eq = eq;
                    config::save_config(&s.cfg);
                }
                self.publish_state();
                json!({ "ok": ok, "state": self.snapshot() })
            }
            DaemonCommand::PlayFindMyChime { side } => {
                let ok = self.aap.lock().unwrap().play_find_my_chime(&side);
                json!({ "ok": ok, "state": self.snapshot() })
            }
            DaemonCommand::SetAutoPause { enabled } => {
                {
                    let mut s = self.shared.lock().unwrap();
                    s.cfg.auto_pause = enabled;
                    config::save_config(&s.cfg);
                }
                self.publish_state();
                json!({ "ok": true, "state": self.snapshot() })
            }
            DaemonCommand::SetNotifications { enabled } => {
                {
                    let mut s = self.shared.lock().unwrap();
                    s.cfg.notifications = enabled;
                    config::save_config(&s.cfg);
                }
                self.publish_state();
                json!({ "ok": true, "state": self.snapshot() })
            }
            DaemonCommand::SetAutoPopup { enabled } => {
                {
                    let mut s = self.shared.lock().unwrap();
                    s.cfg.auto_popup = enabled;
                    config::save_config(&s.cfg);
                }
                self.publish_state();
                json!({ "ok": true, "state": self.snapshot() })
            }
            DaemonCommand::SetBleOpenLidPopup { enabled } => {
                {
                    let mut s = self.shared.lock().unwrap();
                    s.cfg.ble_open_lid_popup = enabled;
                    config::save_config(&s.cfg);
                }
                self.publish_state();
                json!({ "ok": true, "state": self.snapshot() })
            }
            DaemonCommand::SetTheme { theme } => {
                let clean = match theme.to_ascii_lowercase().as_str() {
                    "light" => "light",
                    "auto" => "auto",
                    _ => "dark",
                };
                {
                    let mut s = self.shared.lock().unwrap();
                    s.cfg.theme = clean.to_string();
                    config::save_config(&s.cfg);
                }
                self.publish_state();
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
                {
                    let mut s = self.shared.lock().unwrap();
                    s.cfg.license_key = key;
                    config::save_config(&s.cfg);
                }
                self.publish_state();
                json!({ "ok": true, "message": message, "state": self.snapshot() })
            }
            DaemonCommand::SetCodec { profile } => {
                let card = audio_now.card_name.clone();
                let ok =
                    tokio::task::spawn_blocking(move || audio::set_card_profile(&card, &profile))
                        .await
                        .unwrap_or(false);
                self.refresh_audio_only().await;
                json!({ "ok": ok, "state": self.snapshot() })
            }
            DaemonCommand::SetDefaultSink => {
                let sink = audio_now.sink_name.clone();
                let ok = tokio::task::spawn_blocking(move || audio::set_default_sink(&sink))
                    .await
                    .unwrap_or(false);
                self.refresh_audio_only().await;
                json!({ "ok": ok, "state": self.snapshot() })
            }
            DaemonCommand::SetVolume { value } => {
                let sink = audio_now.sink_name.clone();
                let ok =
                    tokio::task::spawn_blocking(move || audio::set_sink_volume(&sink, value))
                        .await
                        .unwrap_or(false);
                if ok {
                    self.shared.lock().unwrap().audio.volume_pct = value.min(100);
                    self.publish_state();
                }
                json!({ "ok": ok, "state": self.snapshot() })
            }
            DaemonCommand::ToggleMute => {
                let sink = audio_now.sink_name.clone();
                let ok = tokio::task::spawn_blocking(move || audio::toggle_sink_mute(&sink))
                    .await
                    .unwrap_or(false);
                self.refresh_audio_only().await;
                json!({ "ok": ok, "state": self.snapshot() })
            }
            DaemonCommand::SetMicTarget { target } => {
                let Some(dev) = dev_opt else {
                    return json!({ "ok": false, "message": "No active device" });
                };
                let mac = dev.mac.clone();
                let res = tokio::task::spawn_blocking(move || {
                    if target == "airpods" {
                        audio::switch_to_airpods_mic(&mac)
                    } else {
                        audio::switch_to_laptop_mic(&mac)
                    }
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
                self.refresh_audio_only().await;
                match res {
                    Ok(msg) => json!({ "ok": true, "message": msg, "state": self.snapshot() }),
                    Err(e) => json!({ "ok": false, "message": e, "state": self.snapshot() }),
                }
            }
            DaemonCommand::SetMicVolume { value } => {
                let src = if audio_now.in_mic_profile() && !audio_now.source_name.is_empty() {
                    audio_now.source_name.clone()
                } else {
                    audio_now.default_source.clone()
                };
                let ok =
                    tokio::task::spawn_blocking(move || audio::set_source_volume(&src, value))
                        .await
                        .unwrap_or(false);
                self.refresh_audio_only().await;
                json!({ "ok": ok, "state": self.snapshot() })
            }
            DaemonCommand::ToggleMicMute => {
                let src = if audio_now.in_mic_profile() && !audio_now.source_name.is_empty() {
                    audio_now.source_name.clone()
                } else {
                    audio_now.default_source.clone()
                };
                let ok = tokio::task::spawn_blocking(move || audio::toggle_source_mute(&src))
                    .await
                    .unwrap_or(false);
                self.refresh_audio_only().await;
                json!({ "ok": ok, "state": self.snapshot() })
            }
            DaemonCommand::SetAntiHfp { enabled } => {
                let ok = tokio::task::spawn_blocking(move || {
                    audio::set_autoswitch_headset(!enabled)
                })
                .await
                .unwrap_or(false);
                self.refresh_audio_only().await;
                json!({ "ok": ok, "state": self.snapshot() })
            }
        }
    }

    /// Run a 3-second microphone test: pauses MPRIS media, records with live RMS events,
    /// plays back through the current output, and resumes exact previously playing players.
    pub async fn run_mic_test(&self) -> Result<(), String> {
        let playing = mpris::get_playing_players().await;
        if !playing.is_empty() {
            mpris::pause_players(&playing).await;
        }

        let tmp_wav = config::runtime_dir().join("mic_test.wav");
        let _ = fs::create_dir_all(config::runtime_dir());
        let events = self.events.clone();

        let rec_res = tokio::task::spawn_blocking(move || -> Result<std::path::PathBuf, String> {
            use std::io::Read;
            use std::process::{Command, Stdio};

            let mut child = Command::new("pw-record")
                .args([
                    "--rate", "16000", "--channels", "1", "--format", "s16", "-",
                ])
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("pw-record unavailable: {e}"))?;

            let mut stdout = child.stdout.take().ok_or("No stdout")?;
            let total_bytes = 16000 * 2 * 3; // 3 seconds 16kHz mono s16le
            let mut pcm = Vec::with_capacity(total_bytes);
            let mut chunk = [0u8; 1600]; // 50ms chunks (20fps meter)

            while pcm.len() < total_bytes {
                match stdout.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => {
                        pcm.extend_from_slice(&chunk[..n]);
                        let mut sq_sum = 0.0f64;
                        let samples = n / 2;
                        for i in 0..samples {
                            let s = i16::from_le_bytes([chunk[i * 2], chunk[i * 2 + 1]]) as f64;
                            sq_sum += s * s;
                        }
                        let rms = if samples > 0 {
                            (sq_sum / samples as f64).sqrt() / 32768.0
                        } else {
                            0.0
                        };
                        let level = (rms as f32 * 4.2).clamp(0.0, 1.0);
                        let progress = (pcm.len() as f32 / total_bytes as f32).clamp(0.0, 1.0);
                        let _ = events.send(PodStudioEvent::MicTest(MicTestProgress {
                            phase: "recording".into(),
                            level,
                            progress,
                            message: "Recording 3s…".into(),
                        }));
                    }
                    Err(_) => break,
                }
            }
            let _ = child.kill();
            let _ = child.wait();

            // Write minimal valid 16kHz mono WAV header
            let data_len = pcm.len() as u32;
            let mut wav = Vec::with_capacity(44 + pcm.len());
            wav.extend_from_slice(b"RIFF");
            wav.extend_from_slice(&(36 + data_len).to_le_bytes());
            wav.extend_from_slice(b"WAVEfmt ");
            wav.extend_from_slice(&16u32.to_le_bytes());
            wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
            wav.extend_from_slice(&1u16.to_le_bytes()); // mono
            wav.extend_from_slice(&16000u32.to_le_bytes());
            wav.extend_from_slice(&32000u32.to_le_bytes());
            wav.extend_from_slice(&2u16.to_le_bytes());
            wav.extend_from_slice(&16u16.to_le_bytes());
            wav.extend_from_slice(b"data");
            wav.extend_from_slice(&data_len.to_le_bytes());
            wav.extend_from_slice(&pcm);
            fs::write(&tmp_wav, &wav).map_err(|e| e.to_string())?;

            let _ = events.send(PodStudioEvent::MicTest(MicTestProgress {
                phase: "playing".into(),
                level: 0.0,
                progress: 1.0,
                message: "Playing back…".into(),
            }));

            let _ = Command::new("pw-play")
                .arg(&tmp_wav)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();

            let _ = fs::remove_file(&tmp_wav);
            let _ = events.send(PodStudioEvent::MicTest(MicTestProgress {
                phase: "done".into(),
                level: 0.0,
                progress: 1.0,
                message: "Done".into(),
            }));
            Ok(tmp_wav)
        })
        .await;

        if !playing.is_empty() {
            mpris::resume_players(&playing).await;
        }

        match rec_res {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(e)) => {
                let _ = self.events.send(PodStudioEvent::MicTest(MicTestProgress {
                    phase: "error".into(),
                    level: 0.0,
                    progress: 0.0,
                    message: e.clone(),
                }));
                Err(e)
            }
            Err(e) => Err(e.to_string()),
        }
    }

    async fn serve_ipc(self: Arc<Self>) {
        let dir = config::runtime_dir();
        let _ = fs::create_dir_all(&dir);
        let sock_path = config::sock_file();
        let _ = fs::remove_file(&sock_path);

        let Ok(listener) = UnixListener::bind(&sock_path) else {
            return;
        };
        let _ = fs::set_permissions(&sock_path, fs::Permissions::from_mode(0o600));

        while !self.stop.load(Ordering::Relaxed) {
            match tokio::time::timeout(Duration::from_millis(250), listener.accept()).await {
                Ok(Ok((stream, _))) => {
                    let me = self.clone();
                    tokio::spawn(async move {
                        let (r, mut w) = stream.into_split();
                        let mut reader = BufReader::new(r);
                        let mut line = String::new();
                        if reader.read_line(&mut line).await.is_err() || line.trim().is_empty() {
                            return;
                        }
                        let trimmed = line.trim();
                        let resp = if trimmed.contains("\"toggle_popover\"") {
                            let _ = me.events.send(PodStudioEvent::TogglePopover);
                            json!({ "ok": true })
                        } else {
                            match serde_json::from_str::<DaemonCommand>(trimmed) {
                                Ok(cmd) => me.execute(cmd).await,
                                Err(e) => json!({ "ok": false, "error": e.to_string() }),
                            }
                        };
                        let _ = w.write_all(format!("{resp}\n").as_bytes()).await;
                    });
                }
                _ => continue,
            }
        }
        let _ = fs::remove_file(&sock_path);
    }
}
