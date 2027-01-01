//! Unified native Windows orchestrator with automatic KMDF L2CAP upgrade,
//! BLE Continuity fallback, WASAPI audio + Mic Test, SMTC auto-pause, APO Spatial/EQ bridge,
//! Windows Toast notifications, and Named Pipe IPC.

use crate::{audio, ble, components, config, devices, ipc, keys, kmdf_bridge, l2cap, notify, smtc, sound};
use podstudio_core::ble::OpenLidDetector;
use podstudio_core::{
    listening_mode_name, AAPState, AppConfig, AudioStatus, BTDevice, BatteryInfo,
    BleProximityEvent, CachedBattery, DaemonCommand, DriverStatus, Failure, HotkeyConfig, Lang,
    MicTestProgress, PlatformFeatures, ProximityKeys, Reading, StateSnapshot, BROADCAST_MIN_RSSI,
    USUAL_PRESS_MODES,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::broadcast;

/// Background safety poll interval (Bluetooth events & audio are also event-driven).
const POLL_INTERVAL: Duration = Duration::from_secs(2);
/// Readings older than this are marked as cached/stale.
const FRESH_SECS: f64 = 150.0;
/// Minimum RSSI for `connect_on_wear` to avoid connecting across rooms.
const WEAR_MIN_RSSI: i16 = -62;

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
    MicTest(MicTestProgress),
    TogglePopover,
    OpenPopover,
    HotkeysChanged(HotkeyConfig),
}

struct SharedWinState {
    cfg: AppConfig,
    keys: keys::Keyring,
    devices: Vec<BTDevice>,
    audio: AudioStatus,
    aap_state: AAPState,
    kmdf_active: bool,
    /// Last battery seen per device: left, right, case.
    battery: HashMap<String, [Reading; 3]>,
    lid_detector: OpenLidDetector,
    paused_sessions: Vec<String>,
    mic_paused_sessions: Vec<String>,
    prev_in_ear: Option<u8>,
    prev_mic_active: bool,
    warned_low_bat: bool,
    warned_low_case: bool,
    last_wear_connect_ts: f64,
}

impl SharedWinState {
    fn active(&self) -> Option<&BTDevice> {
        self.devices
            .iter()
            .find(|d| d.mac.eq_ignore_ascii_case(&self.cfg.preferred_mac))
            .or_else(|| self.devices.iter().find(|d| d.connected))
            .or_else(|| self.devices.first())
    }

    fn take_battery(&mut self, mac: &str, new: [&BatteryInfo; 3], exact: [bool; 3]) -> bool {
        let now = now_ts();
        let slots = self.battery.entry(mac.to_string()).or_default();
        let mut changed = false;
        for ((slot, info), ex) in slots.iter_mut().zip(new).zip(exact) {
            if slot.take(info, ex, now) {
                changed = true;
            }
        }
        if let Some(level) = slots[2].info.level {
            if slots[2].info.available {
                let save = self
                    .cfg
                    .case_battery_cache
                    .get(mac)
                    .is_none_or(|c| c.level != level || (now - c.ts) > 60.0);
                if save {
                    self.cfg
                        .case_battery_cache
                        .insert(mac.to_string(), CachedBattery { level, ts: now });
                    config::save_config(&self.cfg);
                }
            }
        }
        changed
    }

    fn broadcast_owner(&self, ev: &BleProximityEvent) -> Option<(BTDevice, bool)> {
        // First check proven ownership via stored proximity keys
        for dev in &self.devices {
            if let Some(k) = self.keys.get(&dev.mac) {
                if k.owns(&ev.address) {
                    return Some((dev.clone(), true));
                }
            }
        }
        // Fallback: match active or paired device by model + RSSI
        self.active()
            .filter(|d| d.matches_broadcast(ev))
            .or_else(|| self.devices.iter().find(|d| d.matches_broadcast(ev)))
            .map(|d| (d.clone(), false))
    }
}

enum MediaAction {
    Pause,
    Resume(Vec<String>),
}

pub struct WindowsPodStudioService {
    shared: Arc<Mutex<SharedWinState>>,
    aap: Mutex<l2cap::WinL2capAapClient>,
    packet_log: l2cap::PacketLog,
    head: Arc<sound::Head>,
    events: broadcast::Sender<PodStudioWinEvent>,
    mic_test_running: AtomicBool,
    connecting: AtomicBool,
    stop: Arc<AtomicBool>,
    rt_handle: Option<tokio::runtime::Handle>,
}

impl WindowsPodStudioService {
    fn build(cfg: AppConfig, rt_handle: Option<tokio::runtime::Handle>) -> Arc<Self> {
        let (events, _) = broadcast::channel(128);
        let head = sound::Head::new();
        let _ = head.apply(&cfg.eq, cfg.spatial);

        let mut battery: HashMap<String, [Reading; 3]> = HashMap::new();
        for (mac, c) in &cfg.case_battery_cache {
            let entry = battery.entry(mac.clone()).or_default();
            entry[2] = Reading {
                info: BatteryInfo::from_percent(c.level, false),
                ts: c.ts,
            };
        }

        let kmdf_active = kmdf_bridge::is_kmdf_driver_present();
        let shared = Arc::new(Mutex::new(SharedWinState {
            cfg,
            keys: keys::load(),
            devices: Vec::new(),
            audio: AudioStatus::default(),
            aap_state: AAPState::default(),
            kmdf_active,
            battery,
            lid_detector: OpenLidDetector::new(BROADCAST_MIN_RSSI, 8.0),
            paused_sessions: Vec::new(),
            mic_paused_sessions: Vec::new(),
            prev_in_ear: None,
            prev_mic_active: false,
            warned_low_bat: false,
            warned_low_case: false,
            last_wear_connect_ts: 0.0,
        }));

        let packet_log = l2cap::PacketLog::default();
        let dummy_change = Arc::new(|_| {});
        let dummy_keys = Arc::new(|_: &str, _| {});

        let svc = Arc::new(Self {
            shared,
            aap: Mutex::new(
                l2cap::WinL2capAapClient::new(dummy_change, dummy_keys, packet_log.clone())
                    .with_head(head.clone()),
            ),
            packet_log,
            head,
            events,
            mic_test_running: AtomicBool::new(false),
            connecting: AtomicBool::new(false),
            stop: Arc::new(AtomicBool::new(false)),
            rt_handle,
        });

        let weak_aap = Arc::downgrade(&svc);
        let on_change = Arc::new(move |st: AAPState| {
            if let Some(s) = weak_aap.upgrade() {
                s.on_aap_state(st);
            }
        });
        let weak_keys = Arc::downgrade(&svc);
        let on_keys = Arc::new(move |mac: &str, k: ProximityKeys| {
            if let Some(s) = weak_keys.upgrade() {
                s.on_keys(mac, k);
            }
        });
        *svc.aap.lock().unwrap() =
            l2cap::WinL2capAapClient::new(on_change, on_keys, svc.packet_log.clone())
                .with_head(svc.head.clone());

        svc
    }

    pub fn start(rt_handle: tokio::runtime::Handle) -> Arc<Self> {
        let mut cfg = config::load_config();
        cfg.autostart = config::is_autostart_enabled();
        let svc = Self::build(cfg, Some(rt_handle.clone()));

        // WinRT BLE Continuity 0x004C watcher
        let on_ble = svc.clone();
        let _ = ble::start_ble_watcher(move |ev| on_ble.on_ble_event(ev));

        // Real-time Bluetooth pairing/connection watcher
        let on_bt = svc.clone();
        let _ = devices::start_device_watcher(move || on_bt.refresh());

        // Background poller: audio volume/default sync, pause_on_mic, KMDF hotplug, spatial IMU gate
        let poll = svc.clone();
        let stop_poll = svc.stop.clone();
        std::thread::spawn(move || {
            let mut following_sound = false;
            while !stop_poll.load(Ordering::Relaxed) {
                poll.refresh();
                poll.check_mic_activity();

                // Enable head-tracking IMU for Spatial Audio only while APO reports audio playing
                let want_follow = {
                    let s = poll.shared.lock().unwrap();
                    s.kmdf_active
                        && s.aap_state.aap_connected
                        && s.cfg.spatial.enabled
                        && s.cfg.spatial.follow
                        && poll.head.is_sounding()
                };
                if want_follow != following_sound {
                    following_sound = want_follow;
                    poll.aap.lock().unwrap().follow_for_sound(want_follow);
                }

                std::thread::sleep(POLL_INTERVAL);
            }
        });

        // Named Pipe IPC server (`\\.\pipe\podstudio`) for `podstudio.exe` CLI
        let svc_ipc = svc.clone();
        let stop_ipc = svc.stop.clone();
        rt_handle.spawn(async move {
            ipc::serve_pipe(stop_ipc, move |req| {
                let s = svc_ipc.clone();
                async move { s.handle_ipc_request(req).await }
            })
            .await;
        });

        svc
    }

    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.aap.lock().unwrap().stop();
    }

    pub fn subscribe(&self) -> broadcast::Receiver<PodStudioWinEvent> {
        self.events.subscribe()
    }

    pub fn toggle_window(&self) {
        let _ = self.events.send(PodStudioWinEvent::TogglePopover);
    }

    pub fn open_window(&self) {
        let _ = self.events.send(PodStudioWinEvent::OpenPopover);
    }

    fn publish(&self) {
        let snap = self.snapshot();
        // Write atomic state.json for `podstudio.exe status`
        let dir = config::runtime_dir();
        if fs::create_dir_all(&dir).is_ok() {
            if let Ok(raw) = serde_json::to_string(&snap) {
                let target = config::state_file();
                let tmp = target.with_extension("json.tmp");
                if fs::write(&tmp, raw).is_ok() {
                    let _ = fs::rename(&tmp, &target);
                }
            }
        }
        let _ = self
            .events
            .send(PodStudioWinEvent::StateUpdated(Box::new(snap)));
    }

    fn on_keys(&self, mac: &str, new: ProximityKeys) {
        let mut s = self.shared.lock().unwrap();
        if s.keys.get(mac) != Some(&new) {
            s.keys.insert(mac.to_string(), new);
            keys::save(&s.keys);
        }
    }

    pub fn refresh(&self) {
        let found = devices::list_paired_devices();
        let kmdf_now = kmdf_bridge::is_kmdf_driver_present();

        let (active_opt, need_publish) = {
            let mut s = self.shared.lock().unwrap();
            let list = found.unwrap_or_else(|_| s.devices.clone());
            let active_now = list
                .iter()
                .find(|d| d.mac.eq_ignore_ascii_case(&s.cfg.preferred_mac))
                .or_else(|| list.iter().find(|d| d.connected))
                .or_else(|| list.first())
                .cloned();
            let (mac, name) = active_now
                .as_ref()
                .map(|d| (d.mac.as_str(), d.display_name()))
                .unwrap_or(("", String::new()));
            let au = audio::get_audio_status(mac, &name);

            let key = |v: &[BTDevice]| -> Vec<(String, String, bool)> {
                v.iter()
                    .map(|d| (d.mac.clone(), d.name.clone(), d.connected))
                    .collect()
            };
            let diff = key(&list) != key(&s.devices) || au != s.audio || kmdf_now != s.kmdf_active;

            s.devices = list;
            s.audio = au;
            s.kmdf_active = kmdf_now;

            let connected = active_now.as_ref().is_some_and(|d| d.connected);
            if !connected {
                s.prev_in_ear = None;
                s.paused_sessions.clear();
                s.mic_paused_sessions.clear();
                s.warned_low_bat = false;
                s.aap_state = AAPState::default();
            }
            (active_now, diff)
        };

        // Manage KMDF L2CAP AAP connection lifecycle
        if let Some(dev) = active_opt {
            if dev.connected && kmdf_now {
                let mut aap = self.aap.lock().unwrap();
                if aap.mac() != Some(dev.mac.as_str()) {
                    aap.start(&dev.mac, dev.capabilities.requires_off_mode_unlock);
                }
            } else {
                let mut aap = self.aap.lock().unwrap();
                if aap.mac().is_some() {
                    aap.stop();
                }
            }
        } else {
            let mut aap = self.aap.lock().unwrap();
            if aap.mac().is_some() {
                aap.stop();
            }
        }

        if need_publish {
            self.publish();
        }
    }

    fn check_mic_activity(&self) {
        let (pause_on_mic, source_id, was_active) = {
            let s = self.shared.lock().unwrap();
            if !s.active().is_some_and(|d| d.connected) {
                return;
            }
            (s.cfg.pause_on_mic, s.audio.source_name.clone(), s.prev_mic_active)
        };
        if !pause_on_mic || source_id.is_empty() {
            return;
        }
        let active_now = audio::is_capture_endpoint_active(&source_id);
        if active_now == was_active {
            return;
        }
        self.shared.lock().unwrap().prev_mic_active = active_now;
        if active_now {
            let paused = smtc::pause_playing_sessions();
            if !paused.is_empty() {
                self.shared.lock().unwrap().mic_paused_sessions = paused;
            }
        } else {
            let to_resume = std::mem::take(&mut self.shared.lock().unwrap().mic_paused_sessions);
            if !to_resume.is_empty() {
                let _ = smtc::resume_sessions(&to_resume);
            }
        }
    }

    fn on_aap_state(&self, st: AAPState) {
        let mut media: Option<MediaAction> = None;
        let mut low_notify: Option<(String, String)> = None;

        {
            let mut s = self.shared.lock().unwrap();
            let active = s.active().cloned();
            if let Some(ref dev) = active {
                s.take_battery(&dev.mac, [&st.left, &st.right, &st.case], [true; 3]);

                // Low battery notifications
                if s.cfg.notifications {
                    let threshold = s.cfg.low_battery_warn;
                    if let Some(min_b) = st.min_bud_battery() {
                        if min_b <= threshold
                            && !s.warned_low_bat
                            && !(st.left.charging && st.right.charging)
                        {
                            s.warned_low_bat = true;
                            low_notify =
                                Some((dev.display_name(), Lang::system().low_battery(min_b)));
                        } else if min_b > threshold.saturating_add(5) {
                            s.warned_low_bat = false;
                        }
                    }
                    if st.case.available {
                        if let Some(case_lvl) = st.case.level {
                            if case_lvl <= threshold && !st.case.charging && !s.warned_low_case {
                                s.warned_low_case = true;
                                low_notify =
                                    Some((dev.display_name(), Lang::system().low_case(case_lvl)));
                            } else if case_lvl > threshold.saturating_add(5) {
                                s.warned_low_case = false;
                            }
                        }
                    }
                }
            }

            if s.cfg.auto_pause && st.ear_data_received {
                let count = st.in_ear_count();
                if let Some(prev) = s.prev_in_ear {
                    if count < prev {
                        media = Some(MediaAction::Pause);
                    } else if count > prev && !s.paused_sessions.is_empty() {
                        let list = std::mem::take(&mut s.paused_sessions);
                        media = Some(MediaAction::Resume(list));
                    }
                }
                s.prev_in_ear = Some(count);
            }

            s.aap_state = st;
        }

        match media {
            Some(MediaAction::Pause) => {
                let paused = smtc::pause_playing_sessions();
                if !paused.is_empty() {
                    self.shared.lock().unwrap().paused_sessions = paused;
                }
            }
            Some(MediaAction::Resume(ids)) => {
                let _ = smtc::resume_sessions(&ids);
            }
            None => {}
        }
        if let Some((title, body)) = low_notify {
            notify::send_toast(&title, &body);
        }
        self.publish();
    }

    pub(crate) fn on_ble_event(self: &Arc<Self>, mut ev: BleProximityEvent) {
        let (changed, popup, media, connect_mac) = {
            let mut s = self.shared.lock().unwrap();
            let Some((dev, proven)) = s.broadcast_owner(&ev) else {
                return;
            };
            let exact = s.keys.get(&dev.mac).map_or([false; 3], |k| ev.unlock(k));
            let using_aap = dev.connected && s.aap_state.aap_connected;

            let mut changed = false;
            if !using_aap {
                changed = s.take_battery(&dev.mac, [&ev.left, &ev.right, &ev.case_bat], exact);
            }

            // Ear detection auto-pause via BLE when AAP isn't connected
            let mut media = None;
            if s.cfg.auto_pause && dev.connected && !using_aap {
                let count = u8::from(ev.left_in_ear) + u8::from(ev.right_in_ear);
                if let Some(prev) = s.prev_in_ear {
                    if count < prev {
                        media = Some(MediaAction::Pause);
                    } else if count > prev && !s.paused_sessions.is_empty() {
                        let list = std::mem::take(&mut s.paused_sessions);
                        media = Some(MediaAction::Resume(list));
                    }
                }
                s.prev_in_ear = Some(count);
            }

            // Connect on wear when disconnected, worn nearby, and not busy elsewhere
            let now = now_ts();
            let connect_mac = if !dev.connected
                && s.cfg.connect_on_wear
                && ev.is_worn()
                && !ev.in_use
                && (proven || ev.rssi >= WEAR_MIN_RSSI)
                && (now - s.last_wear_connect_ts) > 15.0
                && !self.connecting.load(Ordering::Relaxed)
            {
                s.last_wear_connect_ts = now;
                Some(dev.mac.clone())
            } else {
                None
            };

            // Hydrate popup event with the paired Classic MAC & best-known battery readings
            ev.address = dev.mac.clone();
            ev.connected = dev.connected;
            if let Some(known) = s.battery.get(&dev.mac) {
                for (reading, shown) in
                    known.iter().zip([&mut ev.left, &mut ev.right, &mut ev.case_bat])
                {
                    if shown.available {
                        *shown = reading.info.clone();
                    } else if let Some(last) = reading.as_cached() {
                        *shown = last;
                    }
                }
            }

            let opened = s.lid_detector.observe(&ev);
            let popup = opened && s.cfg.ble_open_lid_popup && !dev.connected;
            (changed, popup, media, connect_mac)
        };

        match media {
            Some(MediaAction::Pause) => {
                let paused = smtc::pause_playing_sessions();
                if !paused.is_empty() {
                    self.shared.lock().unwrap().paused_sessions = paused;
                }
            }
            Some(MediaAction::Resume(ids)) => {
                let _ = smtc::resume_sessions(&ids);
            }
            None => {}
        }

        if let Some(mac) = connect_mac {
            let me = self.clone();
            if let Some(ref rt) = self.rt_handle {
                rt.spawn(async move {
                    let _ = me.execute(DaemonCommand::Connect { mac: Some(mac) }).await;
                });
            }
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
        let now = now_ts();
        let device = s.active().cloned();
        let mut aap = s.aap_state.clone();

        if let Some(ref dev) = device {
            if let Some(slots) = s.battery.get(&dev.mac) {
                for (reading, slot) in slots.iter().zip([&mut aap.left, &mut aap.right, &mut aap.case])
                {
                    if !slot.available {
                        if now - reading.ts <= FRESH_SECS && reading.info.available {
                            *slot = reading.info.clone();
                        } else if let Some(cached) = reading.as_cached() {
                            *slot = cached;
                        }
                    }
                }
            }
        }

        let win_comp = components::status(&s.audio.sink_name, s.kmdf_active);
        let driver_status = if s.kmdf_active {
            DriverStatus::WindowsKmdfActive
        } else {
            DriverStatus::WindowsBleOnly
        };

        StateSnapshot {
            timestamp: now,
            platform: "windows".into(),
            driver_status,
            features: PlatformFeatures {
                controls: s.kmdf_active,
                connect: true,
                microphone: true,
                codec: false,
                equalizer: win_comp.apo_installed || win_comp.apo_attached,
                nearby: true,
                can_enable_nearby: false,
                sharing: None,
                notifications: true,
                beta: false,
            },
            config: s.cfg.clone(),
            devices: s.devices.clone(),
            active_mac: device.as_ref().map(|d| d.mac.clone()).unwrap_or_default(),
            device,
            audio: s.audio.clone(),
            aap,
            ble_proximity: None,
            packet_log: self.packet_log.last(40),
            windows_components: Some(win_comp),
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

    fn sent(&self, ok: bool) -> Value {
        self.reply(ok.then_some(()).ok_or(Failure::NotReady))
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

    async fn handle_ipc_request(&self, req: Value) -> Value {
        match req["action"].as_str() {
            Some("toggle_popover") => {
                self.toggle_window();
                json!({ "ok": true })
            }
            Some("open_popover") => {
                self.open_window();
                json!({ "ok": true })
            }
            Some("show_popup") => {
                let snap = self.snapshot();
                if let Some(dev) = snap.device {
                    let ev = BleProximityEvent {
                        address: dev.mac.clone(),
                        product_id: u16::from_str_radix(
                            dev.product_id.trim_start_matches("0x"),
                            16,
                        )
                        .unwrap_or(0),
                        model_name: dev.model_name.clone(),
                        asset_key: dev.asset_key.clone(),
                        form_factor: dev.form_factor,
                        left: snap.aap.left.clone(),
                        right: snap.aap.right.clone(),
                        case_bat: snap.aap.case.clone(),
                        lid_open: true,
                        connected: dev.connected,
                        timestamp: now_ts(),
                        ..Default::default()
                    };
                    let _ = self.events.send(PodStudioWinEvent::OpenLidPopup(ev));
                    json!({ "ok": true })
                } else {
                    Failure::NoDevice.to_json()
                }
            }
            _ => match serde_json::from_value::<DaemonCommand>(req) {
                Ok(cmd) => self.execute(cmd).await,
                Err(e) => json!({ "ok": false, "error": e.to_string() }),
            },
        }
    }

    pub async fn run_mic_test(&self) -> Result<(), Failure> {
        if self.mic_test_running.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        let paused = tokio::task::spawn_blocking(smtc::pause_playing_sessions)
            .await
            .unwrap_or_default();

        let source_id = self.shared.lock().unwrap().audio.default_source.clone();
        let events = self.events.clone();
        let res = tokio::task::spawn_blocking(move || {
            audio::run_mic_test(&source_id, move |prog| {
                let _ = events.send(PodStudioWinEvent::MicTest(prog));
            })
        })
        .await;

        if !paused.is_empty() {
            let _ = tokio::task::spawn_blocking(move || smtc::resume_sessions(&paused)).await;
        }

        self.mic_test_running.store(false, Ordering::Release);
        match res {
            Ok(Ok(())) => Ok(()),
            _ => {
                let _ = self.events.send(PodStudioWinEvent::MicTest(MicTestProgress {
                    phase: "error".into(),
                    level: 0.0,
                    progress: 0.0,
                }));
                Err(Failure::MicFailed)
            }
        }
    }

    pub async fn execute(&self, cmd: DaemonCommand) -> Value {
        let (dev_opt, audio_now, cfg_now) = {
            let s = self.shared.lock().unwrap();
            (s.active().cloned(), s.audio.clone(), s.cfg.clone())
        };

        match cmd {
            DaemonCommand::GetState => self.reply(Ok(())),
            DaemonCommand::Refresh => {
                let me_refresh = {
                    let s = self.shared.lock().unwrap();
                    s.kmdf_active
                };
                let _ = me_refresh;
                self.refresh();
                self.reply(Ok(()))
            }
            DaemonCommand::SelectDevice { mac } => {
                let up = mac.to_ascii_uppercase();
                {
                    let mut s = self.shared.lock().unwrap();
                    s.cfg.preferred_mac = up;
                    s.prev_in_ear = None;
                    config::save_config(&s.cfg);
                }
                self.aap.lock().unwrap().stop();
                self.refresh();
                self.reply(Ok(()))
            }
            DaemonCommand::Connect { mac } => {
                let target = mac
                    .or_else(|| dev_opt.as_ref().map(|d| d.mac.clone()))
                    .unwrap_or_default();
                if target.is_empty() {
                    return self.reply(Err(Failure::NoDevice));
                }
                self.connecting.store(true, Ordering::Relaxed);
                let m = target.clone();
                let res = tokio::task::spawn_blocking(move || devices::connect_device(&m)).await;
                self.connecting.store(false, Ordering::Relaxed);
                self.refresh();
                match res {
                    Ok(Ok(())) => self.reply(Ok(())),
                    _ => self.reply(Err(Failure::ConnectFailed)),
                }
            }
            DaemonCommand::Disconnect { mac } => {
                let target = mac
                    .or_else(|| dev_opt.as_ref().map(|d| d.mac.clone()))
                    .unwrap_or_default();
                if target.is_empty() {
                    return self.reply(Err(Failure::NoDevice));
                }
                self.aap.lock().unwrap().stop();
                let m = target.clone();
                let _ = tokio::task::spawn_blocking(move || devices::disconnect_device(&m)).await;
                self.refresh();
                self.reply(Ok(()))
            }

            /* ── AAP Control Commands (via PodStudioAAP.sys) ── */
            DaemonCommand::SetMode { mode } => {
                let ok = self.aap.lock().unwrap().set_listening_mode(mode);
                self.sent(ok)
            }
            DaemonCommand::CycleMode => {
                let mask = dev_opt
                    .as_ref()
                    .and_then(|d| cfg_now.press_modes.get(&d.mac).copied())
                    .unwrap_or(USUAL_PRESS_MODES);
                let nxt = self.aap.lock().unwrap().cycle_listening_mode(mask);
                if let (Some(m), Some(dev)) = (nxt, &dev_opt) {
                    if cfg_now.notifications {
                        notify::send_toast(&dev.display_name(), listening_mode_name(m));
                    }
                }
                let mut out = self.sent(nxt.is_some());
                if let Some(m) = nxt {
                    out["mode"] = json!(m);
                }
                out
            }
            DaemonCommand::SetPressModes { mask } => {
                let clean = mask & 0x0F;
                if clean.count_ones() < 2 {
                    return self.reply(Err(Failure::InvalidValue));
                }
                let ok = self.aap.lock().unwrap().set_press_modes(clean);
                if ok {
                    if let Some(dev) = dev_opt {
                        self.update_config(|cfg| {
                            cfg.press_modes.insert(dev.mac, clean);
                        });
                    }
                }
                self.sent(ok)
            }
            DaemonCommand::SetAdaptiveStrength { value } => {
                self.sent(self.aap.lock().unwrap().set_auto_anc_strength(value))
            }
            DaemonCommand::SetChimeVolume { value } => {
                self.sent(self.aap.lock().unwrap().set_chime_volume(value))
            }
            DaemonCommand::SetConversation { enabled } => {
                self.sent(self.aap.lock().unwrap().set_conversation_detect(enabled))
            }
            DaemonCommand::SetAdaptiveVolume { enabled } => {
                self.sent(self.aap.lock().unwrap().set_adaptive_volume(enabled))
            }
            DaemonCommand::SetOneBudAnc { enabled } => {
                self.sent(self.aap.lock().unwrap().set_one_bud_anc(enabled))
            }
            DaemonCommand::SetMicMode { mode } => {
                self.sent(self.aap.lock().unwrap().set_mic_mode(mode))
            }
            DaemonCommand::SetCrownDirection { direction } => {
                self.sent(self.aap.lock().unwrap().set_crown_direction(direction))
            }
            DaemonCommand::RenameDevice { name } => {
                self.sent(self.aap.lock().unwrap().rename_device(&name))
            }
            DaemonCommand::SetHeadTracking { enabled } => {
                self.sent(self.aap.lock().unwrap().set_head_tracking(enabled))
            }
            DaemonCommand::SetHeartRate { enabled } => {
                self.sent(self.aap.lock().unwrap().set_heart_rate(enabled))
            }
            DaemonCommand::SetOpenTrack { enabled, target } => {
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
                self.reply(ok.then_some(()).ok_or(Failure::InvalidValue))
            }

            /* ── Spatial Audio & Equalizer (PodStudioAPO.dll shared memory) ── */
            DaemonCommand::SetEq { config: eq } => {
                let spatial = {
                    let mut s = self.shared.lock().unwrap();
                    s.cfg.eq = eq.clone();
                    config::save_config(&s.cfg);
                    s.cfg.spatial
                };
                let ok = self.head.apply(&eq, spatial);
                self.publish();
                self.reply(ok.then_some(()).ok_or(Failure::EqFailed))
            }
            DaemonCommand::SetSpatial { enabled, follow } => {
                let (eq, spatial) = {
                    let mut s = self.shared.lock().unwrap();
                    if let Some(e) = enabled {
                        s.cfg.spatial.enabled = e;
                    }
                    if let Some(f) = follow {
                        s.cfg.spatial.follow = f;
                    }
                    config::save_config(&s.cfg);
                    (s.cfg.eq.clone(), s.cfg.spatial)
                };
                let ok = self.head.apply(&eq, spatial);
                if !(spatial.enabled && spatial.follow) {
                    self.aap.lock().unwrap().follow_for_sound(false);
                }
                self.publish();
                self.reply(ok.then_some(()).ok_or(Failure::SpatialFailed))
            }

            /* ── Audio & Microphone (WASAPI + IPolicyConfig) ── */
            DaemonCommand::SetDefaultSink => {
                let sink = audio_now.sink_name.clone();
                let ok = tokio::task::spawn_blocking(move || audio::set_default_endpoint(&sink))
                    .await
                    .unwrap_or(false);
                self.refresh();
                self.reply(ok.then_some(()).ok_or(Failure::AudioFailed))
            }
            DaemonCommand::SetVolume { value } => {
                let sink = audio_now.sink_name.clone();
                let ok =
                    tokio::task::spawn_blocking(move || audio::set_master_volume(&sink, value))
                        .await
                        .unwrap_or(false);
                if ok {
                    self.shared.lock().unwrap().audio.volume_pct = value.min(100);
                    self.publish();
                }
                self.reply(ok.then_some(()).ok_or(Failure::AudioFailed))
            }
            DaemonCommand::ToggleMute => {
                let sink = audio_now.sink_name.clone();
                let ok = tokio::task::spawn_blocking(move || audio::toggle_master_mute(&sink))
                    .await
                    .unwrap_or(false);
                if ok {
                    let mut s = self.shared.lock().unwrap();
                    s.audio.muted = !s.audio.muted;
                    drop(s);
                    self.publish();
                }
                self.reply(ok.then_some(()).ok_or(Failure::AudioFailed))
            }
            DaemonCommand::SetMicTarget { target } => {
                let endpoint = if target == "airpods" {
                    audio_now.source_name.clone()
                } else {
                    audio_now.laptop_source_name.clone()
                };
                if endpoint.is_empty() {
                    return self.reply(Err(Failure::MicFailed));
                }
                let ok =
                    tokio::task::spawn_blocking(move || audio::set_default_endpoint(&endpoint))
                        .await
                        .unwrap_or(false);
                self.refresh();
                self.reply(ok.then_some(()).ok_or(Failure::MicFailed))
            }
            DaemonCommand::SetMicVolume { value } => {
                let src = if audio_now.mic_on_headphones && !audio_now.source_name.is_empty() {
                    audio_now.source_name.clone()
                } else {
                    audio_now.default_source.clone()
                };
                let ok = tokio::task::spawn_blocking(move || audio::set_mic_volume(&src, value))
                    .await
                    .unwrap_or(false);
                self.refresh();
                self.reply(ok.then_some(()).ok_or(Failure::MicFailed))
            }
            DaemonCommand::ToggleMicMute => {
                let src = if audio_now.mic_on_headphones && !audio_now.source_name.is_empty() {
                    audio_now.source_name.clone()
                } else {
                    audio_now.default_source.clone()
                };
                let ok = tokio::task::spawn_blocking(move || audio::toggle_mic_mute(&src))
                    .await
                    .unwrap_or(false);
                self.refresh();
                self.reply(ok.then_some(()).ok_or(Failure::MicFailed))
            }

            /* ── App Preferences & Windows System Components ── */
            DaemonCommand::SetTheme { theme } => self.update_config(|cfg| cfg.theme = theme),
            DaemonCommand::SetAutoPause { enabled } => {
                self.update_config(|cfg| cfg.auto_pause = enabled)
            }
            DaemonCommand::SetPauseOnMic { enabled } => {
                self.update_config(|cfg| cfg.pause_on_mic = enabled)
            }
            DaemonCommand::SetNotifications { enabled } => {
                self.update_config(|cfg| cfg.notifications = enabled)
            }
            DaemonCommand::SetCheckUpdates { enabled } => {
                self.update_config(|cfg| cfg.check_updates = enabled)
            }
            DaemonCommand::SetAutoPopup { enabled } => {
                self.update_config(|cfg| cfg.auto_popup = enabled)
            }
            DaemonCommand::SetBleOpenLidPopup { enabled } => {
                self.update_config(|cfg| cfg.ble_open_lid_popup = enabled)
            }
            DaemonCommand::SetConnectOnWear { enabled } => {
                self.update_config(|cfg| cfg.connect_on_wear = enabled)
            }
            DaemonCommand::SetAutostart { enabled } => {
                let ok = config::set_autostart(enabled);
                if ok {
                    self.update_config(|cfg| cfg.autostart = enabled)
                } else {
                    self.reply(Err(Failure::AudioFailed))
                }
            }
            DaemonCommand::SetHotkeys { hotkeys } => {
                let hk = hotkeys.clone();
                let res = self.update_config(|cfg| cfg.hotkeys = hotkeys);
                let _ = self.events.send(PodStudioWinEvent::HotkeysChanged(hk));
                res
            }
            DaemonCommand::InstallWindowsDriver => {
                let ok = tokio::task::spawn_blocking(components::install_driver_elevated)
                    .await
                    .unwrap_or(false);
                self.refresh();
                self.reply(ok.then_some(()).ok_or(Failure::SharingFailed))
            }
            DaemonCommand::InstallWindowsApo => {
                let sink = audio_now.sink_name.clone();
                let ok =
                    tokio::task::spawn_blocking(move || components::install_apo_elevated(&sink))
                        .await
                        .unwrap_or(false);
                self.refresh();
                self.reply(ok.then_some(()).ok_or(Failure::EqFailed))
            }
            DaemonCommand::UninstallWindowsApo => {
                let sink = audio_now.sink_name.clone();
                let ok =
                    tokio::task::spawn_blocking(move || components::uninstall_apo_elevated(&sink))
                        .await
                        .unwrap_or(false);
                self.refresh();
                self.reply(ok.then_some(()).ok_or(Failure::EqFailed))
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
        let svc = WindowsPodStudioService::build(AppConfig::default(), None);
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
        assert!(snap.features.connect);
        assert!(snap.features.microphone);
        assert!(snap.features.notifications);
    }

    #[test]
    fn ignores_strangers() {
        let svc = service(true);
        svc.on_ble_event(broadcast("AirPods Max"));
        assert_eq!(svc.snapshot().aap.left.level, None);
        assert_eq!(svc.shared.lock().unwrap().prev_in_ear, None);
    }

    #[test]
    fn popup_correlates_paired_classic_mac_and_only_shows_while_disconnected() {
        for connected in [true, false] {
            let svc = service(connected);
            let mut rx = svc.subscribe();
            svc.on_ble_event(broadcast("AirPods Pro 3"));
            let popup = std::iter::from_fn(|| rx.try_recv().ok()).find_map(|e| match e {
                PodStudioWinEvent::OpenLidPopup(ev) => Some(ev),
                _ => None,
            });
            assert_eq!(popup.is_some(), !connected);
            if let Some(ev) = popup {
                assert_eq!(ev.address, "AA:BB:CC:DD:EE:03");
            }
        }
    }
}
