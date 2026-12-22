//! Unified async orchestrator for PodStudio on Linux.
//!
//! Combines zero-polling BlueZ D-Bus signals, Apple Continuity BLE `0x004C` proximity
//! detection, native L2CAP `PSM 0x1001` AAP transport, PipeWire audio control, MPRIS2
//! auto-pause/resume, Unix socket IPC (for `podstudio-cli` / Waybar), and live broadcast events.

use crate::audio;
use crate::bluez::{self, BluezSignal, Scanner};
use crate::config;
use crate::eq::{self, Equalizer};
use crate::l2cap::{L2capAapClient, PacketLog};
use crate::mic;
use crate::mpris;
use crate::system_battery;
use podstudio_core::ble::OpenLidDetector;
use podstudio_core::{
    AAPState, AppConfig, AudioStatus, BTDevice, BatteryInfo, BleProximityEvent, CachedBattery,
    DaemonCommand, DriverStatus, Failure, Lang, PlatformFeatures, StateSnapshot,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;
use tokio::sync::{broadcast, watch};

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
    /// Paused because an app is using the microphone, and how many were in the ears then.
    mic_paused: Vec<String>,
    in_ear_on_mic: u8,
    prev_connected: bool,
    warned_low_bat: bool,
    /// Last battery seen per device this session: left, right, case.
    last_battery: HashMap<String, [BatteryInfo; 3]>,
    /// Last stereo profile per card, to return to after using the microphone.
    last_a2dp: HashMap<String, String>,
    /// The computer microphone in use before switching to the headphones'.
    last_mic: Option<String>,
    /// Microphone being switched to. The audio reported stays as it was until it's done,
    /// so nothing flickers through the steps in between.
    pending_mic: Option<bool>,
    /// Same, for the stereo codec.
    pending_codec: Option<String>,
    /// The user connected from the app: they're looking at it, no pop-up needed.
    popup_quiet_until: f64,
    /// The headphones just connected by themselves, so the case was opened: show the
    /// pop-up as soon as they report their battery, until this time.
    popup_due_until: f64,
    seen_disconnected: bool,
}

impl SharedState {
    /// Keeps the case level for next time, writing to disk only when it moves.
    fn remember_case(&mut self, mac: &str, level: u8) {
        if self.cfg.case_battery_cache.get(mac).is_some_and(|c| c.level == level) {
            return;
        }
        let cached = CachedBattery { level, ts: now_ts() };
        self.cfg.case_battery_cache.insert(mac.to_string(), cached);
        config::save_config(&self.cfg);
    }

    fn set_audio(&mut self, audio: AudioStatus) {
        if self.pending_mic.is_some() || self.pending_codec.is_some() {
            return;
        }
        let from_headphones =
            audio.default_source.starts_with("bluez") || audio.default_source == mic::NODE;
        if !audio.default_source.is_empty() && !from_headphones {
            self.last_mic = Some(audio.default_source.clone());
        }
        if audio.active_profile.starts_with("a2dp") {
            self.last_a2dp
                .insert(audio.card_name.clone(), audio.active_profile.clone());
        }
        self.audio = audio;
    }
}

impl SharedState {
    /// What to play again now that the microphone is off.
    fn take_mic_paused(&mut self) -> Vec<String> {
        if self.aap_state.mic_in_use {
            return Vec::new();
        }
        let players = std::mem::take(&mut self.mic_paused);
        let st = &self.aap_state;
        if self.cfg.auto_pause && st.ear_data_received && st.in_ear_count() < self.in_ear_on_mic {
            // One came out meanwhile: when it's back in.
            self.paused_players.extend(players);
            return Vec::new();
        }
        players
    }
}

/// Browsers cancel the echo of what they play, and take part of the voice with it.
async fn pause_for_mic(shared: Arc<Mutex<SharedState>>) {
    let playing = mpris::get_playing_players().await;
    {
        let mut s = shared.lock().unwrap();
        if !s.aap_state.mic_in_use {
            return;
        }
        for player in &playing {
            if !s.mic_paused.contains(player) {
                s.mic_paused.push(player.clone());
            }
        }
    }
    mpris::pause_players(&playing).await;
}

/// Waits for whatever is playing now, such as the voice message just recorded.
async fn resume_after_mic(shared: Arc<Mutex<SharedState>>) {
    for _ in 0..600 {
        let playing = mpris::get_playing_players().await;
        let players = {
            let mut s = shared.lock().unwrap();
            // Somebody already started these again: they're no longer ours.
            s.mic_paused.retain(|p| !playing.contains(p));
            if s.aap_state.mic_in_use || s.mic_paused.is_empty() {
                return;
            }
            if playing.is_empty() { s.take_mic_paused() } else { Vec::new() }
        };
        if playing.is_empty() {
            mpris::resume_players(&players).await;
            return;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    shared.lock().unwrap().mic_paused.clear();
}

pub struct LinuxPodStudioService {
    shared: Arc<Mutex<SharedState>>,
    /// Never lock this from `on_aap_state`, `snapshot` or anything they call:
    /// the client reports changes while its caller still holds the lock.
    aap: Mutex<L2capAapClient>,
    packet_log: PacketLog,
    eq: Equalizer,
    mic_test_running: AtomicBool,
    /// Held while changing profile, output or microphone: two changes at once get mixed up.
    audio_lock: Arc<tokio::sync::Mutex<()>>,
    /// Counts microphone choices, so that only the last of several quick ones runs.
    mic_choice: AtomicU64,
    connecting: AtomicBool,
    events: broadcast::Sender<PodStudioEvent>,
    system_battery: watch::Sender<system_battery::Level>,
    stop: Arc<AtomicBool>,
    rt_handle: tokio::runtime::Handle,
}

/// Headphones need a moment between two changes of channel. Without it they can stop
/// answering, and the system falls back to call quality.
fn settle(busy: tokio::sync::OwnedMutexGuard<()>) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(900)).await;
        drop(busy);
    });
}

/// Runs a change that rebuilds the headphones' output. Players pause when their output
/// goes away, even for an instant: whatever was playing goes on afterwards.
async fn keep_playing<T>(change: impl std::future::Future<Output = T>) -> T {
    let playing = mpris::get_playing_players().await;
    let result = change.await;
    if !playing.is_empty() {
        tokio::spawn(async move {
            // Some players take a moment to notice.
            for wait in [250, 600] {
                tokio::time::sleep(Duration::from_millis(wait)).await;
                let still = mpris::get_playing_players().await;
                let stopped: Vec<String> =
                    playing.iter().filter(|p| !still.contains(p)).cloned().collect();
                mpris::resume_players(&stopped).await;
            }
        });
    }
    result
}

fn opened_case(dev: &BTDevice, st: &AAPState, now: f64) -> BleProximityEvent {
    BleProximityEvent {
        address: dev.mac.clone(),
        product_id: u16::from_str_radix(dev.product_id.trim_start_matches("0x"), 16).unwrap_or(0),
        model_name: dev.model_name.clone(),
        asset_key: dev.asset_key.clone(),
        form_factor: dev.form_factor,
        rssi: 0,
        left: st.left.clone(),
        right: st.right.clone(),
        case_bat: st.case.clone(),
        lid_open: true,
        lid_counter: 0,
        left_in_ear: false,
        right_in_ear: false,
        is_pairing_mode: false,
        connected: true,
        timestamp: now,
    }
}

/// Right after connecting, AirPods sometimes refuse the stereo channel and BlueZ
/// doesn't try again. That leaves them with call quality sound, or with no sound
/// output at all. Ask for it again.
async fn restore_stereo(mac: String, last_a2dp: Option<String>, audio_lock: Arc<tokio::sync::Mutex<()>>) {
    for (attempt, wait) in [2, 4, 6, 10].into_iter().enumerate() {
        tokio::time::sleep(Duration::from_secs(wait)).await;
        let _busy = audio_lock.lock().await;
        // The output normally takes a few seconds to show up: give it time the first round.
        let missing = |audio: &AudioStatus| lacks_stereo(audio) || (attempt > 0 && lacks_output(audio));
        if !missing(&audio_status(&mac).await) {
            continue;
        }
        // Asking for a channel connects the headphones: don't undo a disconnection.
        if !bluez::list_paired_devices().await.iter().any(|d| d.mac == mac && d.connected) {
            return;
        }
        if bluez::connect_stereo(&mac).await.is_err() {
            continue;
        }
        for _ in 0..10 {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let audio = audio_status(&mac).await;
            if !lacks_stereo(&audio) && !lacks_output(&audio) {
                let _ = keep_playing(tokio::task::spawn_blocking(move || {
                    audio::use_computer_mic(&mac, last_a2dp.as_deref(), None)
                }))
                .await;
                return;
            }
        }
    }
}

async fn audio_status(mac: &str) -> AudioStatus {
    let mac = mac.to_string();
    tokio::task::spawn_blocking(move || audio::get_audio_status(&mac))
        .await
        .unwrap_or_default()
}

/// Connected, but the system has no sound card for them.
fn lacks_output(audio: &AudioStatus) -> bool {
    audio.card_name.is_empty()
}

/// Connected for calls only: there's a card, but no stereo codec to choose.
fn lacks_stereo(audio: &AudioStatus) -> bool {
    !audio.card_name.is_empty() && audio.codecs.is_empty()
}

impl LinuxPodStudioService {
    /// The service's state, without any background task.
    fn build(cfg: AppConfig, rt_handle: tokio::runtime::Handle) -> Arc<Self> {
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
            mic_paused: Vec::new(),
            in_ear_on_mic: 0,
            prev_connected: false,
            warned_low_bat: false,
            last_battery: HashMap::new(),
            last_a2dp: HashMap::new(),
            last_mic: None,
            pending_mic: None,
            pending_codec: None,
            popup_quiet_until: 0.0,
            popup_due_until: 0.0,
            seen_disconnected: false,
        }));

        let svc = Arc::new(Self {
            shared,
            aap: Mutex::new(L2capAapClient::new(Arc::new(|_| {}), PacketLog::default())),
            packet_log: PacketLog::default(),
            eq: Equalizer::new(config::runtime_dir().join("eq.conf")),
            mic_test_running: AtomicBool::new(false),
            audio_lock: Arc::default(),
            mic_choice: AtomicU64::new(0),
            connecting: AtomicBool::new(false),
            events,
            system_battery: watch::Sender::new(None),
            stop: Arc::new(AtomicBool::new(false)),
            rt_handle,
        });

        svc.attach_client();
        svc
    }

    pub fn start(rt_handle: tokio::runtime::Handle) -> Arc<Self> {
        let svc = Self::build(config::load_config(), rt_handle.clone());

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

        rt_handle.spawn(system_battery::share(svc.system_battery.subscribe()));

        // Low-frequency audio-status heartbeat (keeps volume/sink synced if user adjusts OS mixer)
        let svc_hb = svc.clone();
        rt_handle.spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(1));
            let mut ticks = 0u32;
            // The output shows up some seconds after connecting: look more often until then.
            let mut waiting = 0u8;
            loop {
                interval.tick().await;
                if svc_hb.stop.load(Ordering::Relaxed) {
                    break;
                }
                ticks = ticks.wrapping_add(1);
                waiting = if svc_hb.awaits_audio() { waiting.saturating_add(1) } else { 0 };
                if ticks.is_multiple_of(4) || (1..15).contains(&waiting) {
                    svc_hb.refresh_audio_only().await;
                }
            }
        });

        // Look for the case being opened while the headphones aren't connected. In short
        // turns, to go easy on the battery and on other Bluetooth and Wi-Fi traffic.
        let svc_scan = svc.clone();
        rt_handle.spawn(async move {
            let mut scanner = Scanner::default();
            let mut interval = tokio::time::interval(Duration::from_secs(1));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            let mut second = 0u8;
            while !svc_scan.stop.load(Ordering::Relaxed) {
                interval.tick().await;
                second = (second + 1) % 9;
                if svc_scan.wants_scan() && second < 6 {
                    scanner.start().await;
                } else {
                    scanner.stop().await;
                }
            }
            scanner.stop().await;
        });

        // Unix IPC socket listener for `podstudio-cli` and Waybar
        let svc_ipc = svc.clone();
        rt_handle.spawn(async move {
            svc_ipc.serve_ipc().await;
        });

        svc
    }

    /// Creates the AAP client, reporting to this service.
    fn attach_client(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        let on_change = Arc::new(move |st: AAPState| {
            if let Some(s) = weak.upgrade() {
                s.on_aap_state(st);
            }
        });
        *self.aap.lock().unwrap() = L2capAapClient::new(on_change, self.packet_log.clone());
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
            .find(|d| d.connected)
            .or_else(|| devices.first())
    }

    pub fn snapshot(&self) -> StateSnapshot {
        let s = self.shared.lock().unwrap();
        let dev = Self::pick_device(&s.devices, &s.active_mac).cloned();

        let mut aap_st = s.aap_state.clone();
        // Fill gaps (disconnected, closed case) with the last known levels.
        if let Some(ref d) = dev {
            let known = s.last_battery.get(&d.mac);
            for (i, bat) in [&mut aap_st.left, &mut aap_st.right, &mut aap_st.case]
                .into_iter()
                .enumerate()
            {
                if !bat.available {
                    if let Some(last) = known.map(|k| &k[i]).filter(|b| b.level.is_some()) {
                        *bat = last.as_cached();
                    }
                }
            }
            if aap_st.case.level.is_none() {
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
            features: PlatformFeatures {
                nearby: bluez::has_low_energy(),
                controls: true,
                connect: true,
                microphone: true,
                codec: true,
                equalizer: eq::is_available(),
                notifications: true,
                beta: false,
            },
            config: s.cfg.clone(),
            active_mac: dev.as_ref().map(|d| d.mac.clone()).unwrap_or_default(),
            device: dev,
            devices: s.devices.clone(),
            audio: AudioStatus {
                mic_on_headphones: s.pending_mic.unwrap_or(s.audio.mic_on_headphones),
                active_profile: s
                    .pending_codec
                    .clone()
                    .unwrap_or_else(|| s.audio.active_profile.clone()),
                ..s.audio.clone()
            },
            aap: aap_st,
            ble_proximity: s.ble_proximity.clone(),
            packet_log: self.packet_log.last(40),
        }
    }

    fn publish_state(&self) {
        let snap = self.snapshot();
        let level = snap
            .device
            .as_ref()
            .filter(|d| d.connected && snap.aap.aap_connected)
            .and_then(|d| Some((d.mac.clone(), snap.aap.min_bud_battery()?)));
        self.system_battery.send_if_modified(|now| {
            let changed = *now != level;
            *now = level;
            changed
        });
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

    /// Shows the battery pop-up on request.
    fn show_popup(&self) -> Result<(), Failure> {
        let snap = self.snapshot();
        let dev = snap.device.ok_or(Failure::NoDevice)?;
        let mut ev = opened_case(&dev, &snap.aap, now_ts());
        ev.connected = dev.connected;
        let _ = self.events.send(PodStudioEvent::OpenLidPopup(ev));
        Ok(())
    }

    fn wants_scan(&self) -> bool {
        let s = self.shared.lock().unwrap();
        bluez::has_low_energy()
            && s.cfg.ble_open_lid_popup
            && !self.connecting.load(Ordering::Relaxed)
            && !s.devices.is_empty()
            && !s.devices.iter().any(|d| d.connected)
    }

    /// Handles a nearby broadcast. Only this user's own models count: anyone's
    /// headphones broadcast the same way.
    fn on_ble_proximity(&self, mut ev: BleProximityEvent) {
        let (popup, changed) = {
            let mut s = self.shared.lock().unwrap();
            let owner = Self::pick_device(&s.devices, &s.active_mac)
                .filter(|d| d.matches_broadcast(&ev))
                .or_else(|| s.devices.iter().find(|d| d.matches_broadcast(&ev)))
                .cloned();
            let Some(dev) = owner else { return };

            let mut changed = false;
            // While connected, the headphones report exact levels themselves.
            if !dev.connected {
                let known = s.last_battery.entry(dev.mac.clone()).or_default();
                for (slot, new) in known.iter_mut().zip([&ev.left, &ev.right, &ev.case_bat]) {
                    if new.available && slot != new {
                        *slot = new.clone();
                        changed = true;
                    }
                }
                if let Some(level) = ev.case_bat.level {
                    s.remember_case(&dev.mac, level);
                }
            }

            // The broadcast address is random: connecting needs the paired one.
            ev.address = dev.mac.clone();
            let opened = s.lid_detector.observe(&ev);
            s.ble_proximity = Some(ev.clone());
            (
                opened && s.cfg.ble_open_lid_popup && !dev.connected,
                changed,
            )
        };

        if popup {
            let _ = self.events.send(PodStudioEvent::OpenLidPopup(ev));
        }
        if changed {
            self.publish_state();
        }
    }

    fn on_aap_state(&self, st: AAPState) {
        let mut to_pause = false;
        let mut before_pause = 0u8;
        let mut to_resume: Vec<String> = Vec::new();
        let mut notify_low: Option<(String, u8)> = None;
        let mut popup = None;
        let mut mic_started = false;
        let mut mic_ended = false;

        {
            let mut s = self.shared.lock().unwrap();
            let active_dev = Self::pick_device(&s.devices, &s.active_mac).cloned();

            if let Some(dev) = &active_dev {
                let known = s.last_battery.entry(dev.mac.clone()).or_default();
                for (slot, new) in known.iter_mut().zip([&st.left, &st.right, &st.case]) {
                    if new.available {
                        *slot = new.clone();
                    }
                }
                if let (true, Some(level)) = (st.case.available, st.case.level) {
                    s.remember_case(&dev.mac, level);
                }
            }

            let prev_count = s.prev_in_ear_count;
            if s.cfg.auto_pause && st.ear_data_received {
                let now_count = st.in_ear_count();
                if let Some(prev) = prev_count {
                    if now_count < prev {
                        to_pause = true;
                        before_pause = prev;
                    } else if now_count > prev && !s.paused_players.is_empty() {
                        let players = std::mem::take(&mut s.paused_players);
                        if st.mic_in_use {
                            // Not over a recording: when it ends.
                            s.mic_paused.extend(players);
                        } else {
                            to_resume = players;
                        }
                    }
                }
                s.prev_in_ear_count = Some(now_count);
            }

            if st.mic_in_use && !s.aap_state.mic_in_use {
                mic_started = s.cfg.pause_on_mic;
                s.in_ear_on_mic = st.in_ear_count();
            } else if !st.mic_in_use && s.aap_state.mic_in_use {
                if !st.aap_connected {
                    // They're gone: it would play on the speakers.
                    s.mic_paused.clear();
                }
                mic_ended = !s.mic_paused.is_empty();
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

            let now = now_ts();
            let reported = st.left.available || st.right.available;
            let due = reported && now < s.popup_due_until;
            // The case reports its battery only while it's open.
            let opened = st.case.available && !s.aap_state.case.available;
            if let Some(dev) = active_dev.filter(|_| due || opened) {
                s.popup_due_until = 0.0;
                let recent = !s.lid_detector.trigger(now);
                if s.cfg.ble_open_lid_popup && now >= s.popup_quiet_until && (due || !recent) {
                    popup = Some((dev, now));
                }
            }

            s.aap_state = st;
        }
        if let Some((dev, now)) = popup {
            // The snapshot knows the last level of whatever isn't reporting now.
            let ev = opened_case(&dev, &self.snapshot().aap, now);
            let _ = self.events.send(PodStudioEvent::OpenLidPopup(ev));
        }

        if mic_started {
            self.rt_handle.spawn(pause_for_mic(self.shared.clone()));
        }
        if mic_ended {
            self.rt_handle.spawn(resume_after_mic(self.shared.clone()));
        }
        if to_pause {
            let shared = self.shared.clone();
            self.rt_handle.spawn(async move {
                let playing = mpris::get_playing_players().await;
                if !playing.is_empty() {
                    mpris::pause_players(&playing).await;
                    // Put back in while we were pausing: carry on right away.
                    let back = {
                        let mut s = shared.lock().unwrap();
                        let back = s.prev_in_ear_count.is_some_and(|now| now >= before_pause);
                        if !back {
                            s.paused_players = playing.clone();
                        }
                        back
                    };
                    if back {
                        mpris::resume_players(&playing).await;
                    }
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
                mpris::notify(&name, &Lang::system().low_battery(min_b)).await;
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
                let (newly, want_notify, last_a2dp) = {
                    let mut s = self.shared.lock().unwrap();
                    let newly = !s.prev_connected;
                    s.prev_connected = true;
                    if newly {
                        s.warned_low_bat = false;
                        let now = now_ts();
                        // Already connected when we started: nobody opened anything.
                        if s.seen_disconnected && now >= s.popup_quiet_until {
                            s.popup_due_until = now + 20.0;
                        }
                    }
                    s.set_audio(au.clone());
                    let last_a2dp = s.last_a2dp.get(&au.card_name).cloned();
                    let popup = s.cfg.ble_open_lid_popup && s.popup_due_until > 0.0;
                    (newly, newly && s.cfg.notifications && !popup, last_a2dp)
                };
                if newly {
                    self.rt_handle.spawn(restore_stereo(
                        dev.mac.clone(),
                        last_a2dp,
                        self.audio_lock.clone(),
                    ));
                }

                {
                    let mut aap = self.aap.lock().unwrap();
                    if aap.mac() != Some(dev.mac.as_str()) {
                        let stereo_mic = dev.has_stereo_mic().then(|| dev.display_name());
                        aap.start(&dev.mac, dev.capabilities.requires_off_mode_unlock, stereo_mic);
                    }
                }
                self.sync_eq().await;
                self.publish_state();
                if want_notify {
                    let title = dev.display_name();
                    let body = format!("{} · {}", Lang::system().connected(), au.codec_label());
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
            s.seen_disconnected = true;
            s.popup_due_until = 0.0;
            s.prev_in_ear_count = None;
            s.paused_players.clear();
            s.mic_paused.clear();
            s.audio = AudioStatus {
                autoswitch_headset: autoswitch,
                ..Default::default()
            };
            s.aap_state = AAPState::default();
        }
        self.sync_eq().await;
        self.publish_state();
    }

    /// Connected, but the system hasn't created the audio output yet.
    fn awaits_audio(&self) -> bool {
        let s = self.shared.lock().unwrap();
        s.audio.sink_name.is_empty()
            && Self::pick_device(&s.devices, &s.active_mac).is_some_and(|d| d.connected)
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
            let before = s.audio.clone();
            s.set_audio(au);
            s.audio != before
        };
        if changed {
            self.sync_eq().await;
            self.publish_state();
        }
    }

    /// Runs the equalizer on the headphones' output while they play in stereo.
    async fn sync_eq(&self) -> bool {
        let (sink, cfg) = {
            let s = self.shared.lock().unwrap();
            let sink = (!s.audio.in_mic_profile()).then(|| s.audio.sink_name.clone());
            (sink, s.cfg.eq.clone())
        };
        tokio::task::block_in_place(|| self.eq.apply(sink.as_deref(), &cfg))
    }

    /// Changes the settings, saves them and reports the new state.
    fn update_config(&self, change: impl FnOnce(&mut AppConfig)) -> Value {
        {
            let mut s = self.shared.lock().unwrap();
            change(&mut s.cfg);
            config::save_config(&s.cfg);
        }
        self.publish_state();
        self.reply(Ok(()))
    }

    fn reply(&self, result: Result<(), Failure>) -> Value {
        let mut out = match result {
            Ok(()) => json!({ "ok": true }),
            Err(f) => f.to_json(),
        };
        out["state"] = json!(self.snapshot());
        out
    }

    /// Replies to a command sent to the headphones.
    fn sent(&self, ok: bool) -> Value {
        self.reply(ok.then_some(()).ok_or(Failure::NotReady))
    }

    /// Runs a blocking sound command, then re-reads the sound state.
    async fn audio_command(
        &self,
        failure: Failure,
        run: impl FnOnce() -> bool + Send + 'static,
    ) -> Value {
        let _busy = self.audio_lock.lock().await;
        let ok = tokio::task::spawn_blocking(run).await.unwrap_or(false);
        self.refresh_audio_only().await;
        self.reply(ok.then_some(()).ok_or(failure))
    }

    pub async fn execute(&self, cmd: DaemonCommand) -> Value {
        let (dev_opt, audio_now) = {
            let s = self.shared.lock().unwrap();
            (
                Self::pick_device(&s.devices, &s.active_mac).cloned(),
                s.audio.clone(),
            )
        };

        let aap = || self.aap.lock().unwrap();
        let mic = if audio_now.in_mic_profile() && !audio_now.source_name.is_empty() {
            audio_now.source_name.clone()
        } else {
            audio_now.default_source.clone()
        };
        let sink = audio_now.sink_name.clone();

        match cmd {
            DaemonCommand::GetState => self.reply(Ok(())),
            DaemonCommand::Refresh => {
                // "Try again": restart a control channel that isn't open.
                if !aap().state().aap_connected {
                    aap().stop();
                }
                self.refresh().await;
                self.reply(Ok(()))
            }
            DaemonCommand::SelectDevice { mac } => {
                let mac = mac.to_ascii_uppercase();
                {
                    let mut s = self.shared.lock().unwrap();
                    s.active_mac = mac.clone();
                    s.cfg.preferred_mac = mac;
                    s.prev_in_ear_count = None;
                    s.prev_connected = false;
                    s.paused_players.clear();
                    s.mic_paused.clear();
                    s.aap_state = AAPState::default();
                    config::save_config(&s.cfg);
                }
                aap().stop();
                self.refresh().await;
                self.reply(Ok(()))
            }
            DaemonCommand::Connect { mac } => {
                let Some(target) = mac.or(dev_opt.map(|d| d.mac)) else {
                    return self.reply(Err(Failure::NoDevice));
                };
                self.shared.lock().unwrap().popup_quiet_until = now_ts() + 20.0;
                self.connecting.store(true, Ordering::Relaxed);
                let connected = bluez::connect_device(&target).await;
                self.connecting.store(false, Ordering::Relaxed);
                if let Err(failure) = connected {
                    return self.reply(Err(failure));
                }
                {
                    // The pop-up may connect headphones other than the selected ones.
                    let mut s = self.shared.lock().unwrap();
                    if s.active_mac != target {
                        s.active_mac = target.clone();
                        s.cfg.preferred_mac = target.clone();
                        config::save_config(&s.cfg);
                    }
                }
                let _ = tokio::task::spawn_blocking(move || {
                    audio::set_default_sink(&audio::get_audio_status(&target).sink_name)
                })
                .await;
                self.refresh().await;
                self.reply(Ok(()))
            }
            DaemonCommand::Disconnect { mac } => {
                let Some(target) = mac.or(dev_opt.map(|d| d.mac)) else {
                    return self.reply(Err(Failure::NoDevice));
                };
                let result = bluez::disconnect_device(&target).await;
                self.refresh().await;
                self.reply(result)
            }
            DaemonCommand::SetMode { mode } => {
                let ok = aap().set_listening_mode(mode);
                self.sent(ok)
            }
            DaemonCommand::CycleMode => {
                let next = aap().cycle_listening_mode();
                if let (Some(mode), Some(dev)) = (next, dev_opt) {
                    if self.shared.lock().unwrap().cfg.notifications {
                        self.rt_handle.spawn(async move {
                            mpris::notify(&dev.display_name(), Lang::system().mode(mode)).await;
                        });
                    }
                }
                let mut out = self.sent(next.is_some());
                out["mode"] = json!(next);
                out
            }
            DaemonCommand::SetModeConfigs { mask } => {
                let ok = aap().set_listening_mode_configs(mask);
                self.sent(ok)
            }
            DaemonCommand::SetAdaptiveStrength { value } => {
                let ok = aap().set_auto_anc_strength(value);
                self.sent(ok)
            }
            DaemonCommand::SetChimeVolume { value } => {
                let ok = aap().set_chime_volume(value);
                self.sent(ok)
            }
            DaemonCommand::SetConversation { enabled } => {
                let ok = aap().set_conversation_detect(enabled);
                self.sent(ok)
            }
            DaemonCommand::SetAdaptiveVolume { enabled } => {
                let ok = aap().set_adaptive_volume(enabled);
                self.sent(ok)
            }
            DaemonCommand::SetOneBudAnc { enabled } => {
                let ok = aap().set_one_bud_anc(enabled);
                self.sent(ok)
            }
            DaemonCommand::SetLoudSoundReduction { enabled } => {
                let ok = aap().set_loud_sound_reduction(enabled);
                self.sent(ok)
            }
            DaemonCommand::SetHeadGestures { enabled } => {
                let ok = aap().set_head_gestures(enabled);
                self.sent(ok)
            }
            DaemonCommand::SetMicMode { mode } => {
                let ok = aap().set_mic_mode(mode);
                self.sent(ok)
            }
            DaemonCommand::SetStemAction { side, stem_action } => {
                let ok = aap().set_stem_action(&side, stem_action);
                self.sent(ok)
            }
            DaemonCommand::SetCrownDirection { direction } => {
                let ok = aap().set_crown_direction(direction);
                self.sent(ok)
            }
            DaemonCommand::RenameDevice { name } => {
                let ok = aap().rename_device(&name);
                self.sent(ok)
            }
            DaemonCommand::SetHeadTracking { enabled } => {
                let ok = aap().set_head_tracking(enabled);
                self.sent(ok)
            }
            DaemonCommand::SetOpenTrack { enabled, target } => {
                if !aap().set_opentrack(enabled, target.as_deref()) {
                    return self.reply(Err(Failure::InvalidValue));
                }
                if let Some(target) = target {
                    return self.update_config(|cfg| cfg.opentrack_target = target);
                }
                self.reply(Ok(()))
            }
            DaemonCommand::SetCustomTransparency { config: ct } => {
                let ok = aap().set_custom_transparency(ct);
                self.sent(ok)
            }
            DaemonCommand::PlayFindMyChime { side } => {
                let ok = aap().play_find_my_chime(&side);
                self.sent(ok)
            }
            DaemonCommand::SetEq { config: eq } => {
                if eq.enabled && !eq::is_available() {
                    return self.reply(Err(Failure::Unsupported));
                }
                self.update_config(|cfg| cfg.eq = eq);
                let ok = self.sync_eq().await;
                self.reply(ok.then_some(()).ok_or(Failure::EqFailed))
            }
            DaemonCommand::SetPauseOnMic { enabled } => {
                self.update_config(|cfg| cfg.pause_on_mic = enabled)
            }
            DaemonCommand::SetAutoPause { enabled } => {
                self.update_config(|cfg| cfg.auto_pause = enabled)
            }
            DaemonCommand::SetNotifications { enabled } => {
                self.update_config(|cfg| cfg.notifications = enabled)
            }
            DaemonCommand::SetAutoPopup { enabled } => {
                self.update_config(|cfg| cfg.auto_popup = enabled)
            }
            DaemonCommand::SetBleOpenLidPopup { enabled } => {
                self.update_config(|cfg| cfg.ble_open_lid_popup = enabled)
            }
            DaemonCommand::SetTheme { theme } => {
                if !matches!(theme.as_str(), "light" | "dark" | "auto") {
                    return self.reply(Err(Failure::InvalidValue));
                }
                self.update_config(|cfg| cfg.theme = theme)
            }
            DaemonCommand::SetCodec { profile } => {
                let Some(dev) = dev_opt else {
                    return self.reply(Err(Failure::NoDevice));
                };
                self.shared.lock().unwrap().pending_codec = Some(profile.clone());
                self.publish_state();
                let busy = self.audio_lock.clone().lock_owned().await;
                let ok = keep_playing(tokio::task::spawn_blocking(move || {
                    audio::change_codec(&dev.mac, &profile)
                }))
                .await
                .unwrap_or(false);
                settle(busy);
                self.shared.lock().unwrap().pending_codec = None;
                self.refresh_audio_only().await;
                self.reply(ok.then_some(()).ok_or(Failure::AudioFailed))
            }
            DaemonCommand::SetDefaultSink => {
                self.audio_command(Failure::AudioFailed, move || audio::set_default_sink(&sink))
                    .await
            }
            DaemonCommand::SetVolume { value } => {
                let ok = tokio::task::spawn_blocking(move || audio::set_sink_volume(&sink, value))
                    .await
                    .unwrap_or(false);
                if ok {
                    self.shared.lock().unwrap().audio.volume_pct = value.min(100);
                    self.publish_state();
                }
                self.reply(ok.then_some(()).ok_or(Failure::AudioFailed))
            }
            DaemonCommand::ToggleMute => {
                self.audio_command(Failure::AudioFailed, move || audio::toggle_sink_mute(&sink))
                    .await
            }
            DaemonCommand::SetMicTarget { target } => {
                let Some(dev) = dev_opt else {
                    return self.reply(Err(Failure::NoDevice));
                };
                let headphones = target == "airpods";
                let choice = self.mic_choice.fetch_add(1, Ordering::SeqCst) + 1;
                let is_last = || self.mic_choice.load(Ordering::SeqCst) == choice;
                self.shared.lock().unwrap().pending_mic = Some(headphones);
                self.publish_state();

                let busy = self.audio_lock.clone().lock_owned().await;
                // Several quick clicks become one change, or none.
                tokio::time::sleep(Duration::from_millis(150)).await;
                if !is_last() {
                    return self.reply(Ok(()));
                }
                let (a2dp, mic) = {
                    let s = self.shared.lock().unwrap();
                    let a2dp = s.last_a2dp.get(&s.audio.card_name).cloned();
                    (a2dp, s.last_mic.clone())
                };
                let now = audio_status(&dev.mac).await;
                let stereo_mic = now.stereo_mic;
                // In call mode with a better microphone to offer: change to that one.
                let improvable = headphones && stereo_mic && now.in_mic_profile();
                if now.mic_on_headphones == headphones && !improvable {
                    self.shared.lock().unwrap().pending_mic = None;
                    self.refresh_audio_only().await;
                    self.publish_state();
                    return self.reply(Ok(()));
                }
                let result = keep_playing(tokio::task::spawn_blocking(move || {
                    if headphones && stereo_mic {
                        audio::use_stereo_mic(&dev.mac, a2dp.as_deref())
                    } else if headphones {
                        audio::use_headphone_mic(&dev.mac)
                    } else {
                        audio::use_computer_mic(&dev.mac, a2dp.as_deref(), mic.as_deref())
                    }
                }))
                .await
                .unwrap_or(Err(Failure::MicFailed));
                settle(busy);
                if is_last() {
                    self.shared.lock().unwrap().pending_mic = None;
                }
                self.refresh_audio_only().await;
                self.reply(result)
            }
            DaemonCommand::SetMicVolume { value } => {
                self.audio_command(Failure::MicFailed, move || {
                    audio::set_source_volume(&mic, value)
                })
                .await
            }
            DaemonCommand::ToggleMicMute => {
                self.audio_command(Failure::MicFailed, move || audio::toggle_source_mute(&mic))
                    .await
            }
            DaemonCommand::SetAntiHfp { enabled } => {
                self.audio_command(Failure::AudioFailed, move || {
                    audio::set_autoswitch_headset(!enabled)
                })
                .await
            }
        }
    }

    /// Run a 3-second microphone test: pauses MPRIS media, records with live RMS events,
    /// plays back through the current output, and resumes exact previously playing players.
    pub async fn run_mic_test(&self) -> Result<(), Failure> {
        if self.mic_test_running.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        let result = self.mic_test().await;
        self.mic_test_running.store(false, Ordering::Release);
        if result.is_err() {
            let _ = self.events.send(PodStudioEvent::MicTest(MicTestProgress {
                phase: "error".into(),
                level: 0.0,
                progress: 0.0,
            }));
        }
        result
    }

    async fn mic_test(&self) -> Result<(), Failure> {
        let playing = mpris::get_playing_players().await;
        if !playing.is_empty() {
            mpris::pause_players(&playing).await;
        }

        let tmp_wav = config::runtime_dir().join("mic_test.wav");
        let _ = fs::create_dir_all(config::runtime_dir());
        let events = self.events.clone();
        let _busy = self.audio_lock.lock().await;
        let source = {
            let s = self.shared.lock().unwrap();
            s.audio.default_source.clone()
        };

        let rec_res = tokio::task::spawn_blocking(move || -> Result<std::path::PathBuf, String> {
            use std::io::Read;
            use std::process::{Command, Stdio};

            let mut child = Command::new("pw-record")
                .args(["--target", if source.is_empty() { "auto" } else { &source }])
                .args(["--rate", "16000", "--channels", "1", "--format", "s16", "-"])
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
            }));

            if pcm.is_empty() {
                return Err("nothing recorded".into());
            }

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
            }));
            Ok(tmp_wav)
        })
        .await;

        if !playing.is_empty() {
            mpris::resume_players(&playing).await;
        }

        match rec_res {
            Ok(Ok(_)) => Ok(()),
            _ => Err(Failure::MicFailed),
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
                        } else if trimmed.contains("\"show_popup\"") {
                            me.reply(me.show_popup())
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

#[cfg(test)]
mod tests {
    use super::*;
    use podstudio_core::state::{EAR_IN_EAR, EAR_OUT_OF_EAR};
    use podstudio_core::{FormFactor, MODE_ANC, MODE_TRANSPARENCY};
    use std::os::fd::OwnedFd;

    const MAC: &str = "AA:BB:CC:DD:EE:03";

    fn device(mac: &str, connected: bool) -> BTDevice {
        let mut dev = BTDevice {
            mac: mac.into(),
            name: "Test".into(),
            connected,
            paired: true,
            product_id: "0x2027".into(),
            vendor_id: "004c".into(),
            ..Default::default()
        };
        dev.hydrate_capabilities();
        dev
    }

    /// A service without BlueZ, IPC or timers, in throwaway directories.
    fn service(connected: bool) -> (tokio::runtime::Runtime, Arc<LinuxPodStudioService>) {
        static ENV: std::sync::Once = std::sync::Once::new();
        ENV.call_once(|| {
            let dir = std::env::temp_dir().join(format!("podstudio-test-{}", std::process::id()));
            std::env::set_var("XDG_CONFIG_HOME", dir.join("config"));
            std::env::set_var("XDG_RUNTIME_DIR", dir.join("run"));
        });
        let rt = tokio::runtime::Runtime::new().unwrap();
        let cfg = AppConfig {
            notifications: false,
            ..Default::default()
        };
        let svc = LinuxPodStudioService::build(cfg, rt.handle().clone());
        svc.shared.lock().unwrap().devices = vec![device(MAC, connected)];
        (rt, svc)
    }

    /// Fails instead of hanging if `f` deadlocks.
    fn within_5s<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(f());
        });
        rx.recv_timeout(Duration::from_secs(5))
            .expect("deadlock: no answer within 5 s")
    }

    fn link(svc: &LinuxPodStudioService) -> OwnedFd {
        svc.aap.lock().unwrap().start_over_socketpair(MAC)
    }

    fn broadcast(model: &str, case: u8) -> BleProximityEvent {
        BleProximityEvent {
            address: "5A:11:22:33:44:55".into(),
            product_id: 0x2027,
            model_name: model.into(),
            asset_key: "airpods_pro".into(),
            form_factor: FormFactor::InEarPro,
            rssi: -45,
            left: BatteryInfo::from_ble_nibble(9, false),
            right: BatteryInfo::from_ble_nibble(9, false),
            case_bat: BatteryInfo::from_ble_nibble(case, false),
            lid_open: true,
            lid_counter: 1,
            left_in_ear: false,
            right_in_ear: false,
            is_pairing_mode: false,
            connected: false,
            timestamp: 100.0,
        }
    }

    #[test]
    fn changing_mode_does_not_deadlock() {
        let (rt, svc) = service(true);
        let _peer = link(&svc);
        let handle = rt.handle().clone();
        let state = within_5s(move || {
            for mode in [MODE_TRANSPARENCY, MODE_ANC] {
                let r = handle.block_on(svc.execute(DaemonCommand::SetMode { mode }));
                assert_eq!(r["ok"], true);
            }
            svc.snapshot()
        });
        assert_eq!(state.aap.listening_mode, Some(MODE_ANC));
        assert!(!state.packet_log.is_empty());
    }

    #[test]
    fn stopping_a_live_link_does_not_deadlock() {
        let (_rt, svc) = service(true);
        for _ in 0..20 {
            let _peer = link(&svc);
            std::thread::sleep(Duration::from_millis(5));
            let s = svc.clone();
            within_5s(move || s.aap.lock().unwrap().stop());
        }
        assert!(!svc.snapshot().aap.aap_connected);
    }

    #[test]
    fn link_lost_while_changing_settings() {
        let (rt, svc) = service(true);
        let peer = link(&svc);
        let handle = rt.handle().clone();
        within_5s(move || {
            drop(peer);
            for i in 0..200 {
                let enabled = i % 2 == 0;
                handle.block_on(svc.execute(DaemonCommand::SetConversation { enabled }));
            }
        });
    }

    #[test]
    fn failures_carry_a_reason() {
        let (rt, svc) = service(true);
        let r = rt.block_on(svc.execute(DaemonCommand::SetMode { mode: MODE_ANC }));
        assert_eq!(r["ok"], false);
        assert_eq!(r["code"], "not_ready");
        assert!(r["error"].is_string());
    }

    #[test]
    fn opening_the_case_while_connected_shows_the_popup_once() {
        let (_rt, svc) = service(true);
        let mut rx = svc.events.subscribe();
        let mut popups = move || {
            let mut n = 0;
            while let Ok(ev) = rx.try_recv() {
                if let PodStudioEvent::OpenLidPopup(ev) = ev {
                    assert!(ev.connected);
                    n += 1;
                }
            }
            n
        };
        let closed = AAPState::default();
        let open = AAPState {
            case: BatteryInfo::from_ble_nibble(6, false),
            ..Default::default()
        };

        svc.on_aap_state(open.clone());
        assert_eq!(popups(), 1);
        // More reports with the lid still open, and a quick close and open.
        svc.on_aap_state(open.clone());
        svc.on_aap_state(closed.clone());
        svc.on_aap_state(open.clone());
        assert_eq!(popups(), 0);

        // Right after connecting from the app there's no need for it.
        svc.on_aap_state(closed);
        {
            let mut s = svc.shared.lock().unwrap();
            s.lid_detector.last_trigger_ts = 0.0;
            s.popup_quiet_until = now_ts() + 20.0;
        }
        svc.on_aap_state(open);
        assert_eq!(popups(), 0);
    }

    #[test]
    fn connecting_by_themselves_shows_the_popup() {
        let (_rt, svc) = service(true);
        let mut rx = svc.events.subscribe();
        svc.shared.lock().unwrap().remember_case(MAC, 40);
        svc.shared.lock().unwrap().popup_due_until = now_ts() + 20.0;
        // They were away before: later reports mustn't bring it back.
        svc.shared.lock().unwrap().seen_disconnected = true;

        // Linked, but no levels yet.
        svc.on_aap_state(AAPState::default());
        let buds = AAPState {
            left: BatteryInfo::from_ble_nibble(9, false),
            ..Default::default()
        };
        svc.on_aap_state(buds.clone());
        svc.on_aap_state(buds);
        let mut shown = Vec::new();
        while let Ok(ev) = rx.try_recv() {
            if let PodStudioEvent::OpenLidPopup(ev) = ev {
                shown.push(ev);
            }
        }
        assert_eq!(shown.len(), 1);
        assert!(shown[0].connected);
        assert_eq!(shown[0].case_bat.level, Some(40));
    }

    #[test]
    fn music_comes_back_after_the_microphone_unless_an_earbud_is_out() {
        let (_rt, svc) = service(true);
        let ears = |secondary_ear, mic_in_use| AAPState {
            aap_connected: true,
            ear_data_received: true,
            primary_ear: EAR_IN_EAR,
            secondary_ear,
            mic_in_use,
            ..Default::default()
        };
        let mut s = svc.shared.lock().unwrap();
        s.in_ear_on_mic = 2;
        s.mic_paused = vec!["music".into()];

        s.aap_state = ears(EAR_IN_EAR, true);
        assert!(s.take_mic_paused().is_empty());
        s.aap_state = ears(EAR_IN_EAR, false);
        assert_eq!(s.take_mic_paused(), ["music"]);

        s.mic_paused = vec!["music".into()];
        s.aap_state = ears(EAR_OUT_OF_EAR, false);
        assert!(s.take_mic_paused().is_empty());
        assert_eq!(s.paused_players, ["music"]);
    }

    #[test]
    fn microphone_choice_holds_while_the_system_changes() {
        let (_rt, svc) = service(true);
        svc.shared.lock().unwrap().audio.volume_pct = 60;
        svc.shared.lock().unwrap().pending_mic = Some(true);
        // Half-way: the old output is gone and there's no volume to read.
        svc.shared.lock().unwrap().set_audio(AudioStatus::default());
        svc.on_aap_state(AAPState::default());
        let audio = svc.snapshot().audio;
        assert!(audio.mic_on_headphones);
        assert_eq!(audio.volume_pct, 60);
    }

    #[test]
    fn strangers_headphones_are_ignored() {
        let (_rt, svc) = service(false);
        let mut events = svc.subscribe();
        svc.on_ble_proximity(broadcast("AirPods Max", 3));
        assert!(events.try_recv().is_err());
        assert_eq!(svc.snapshot().aap.case.level, None);
    }

    #[test]
    fn own_case_opens_the_popup_and_updates_battery() {
        let (_rt, svc) = service(false);
        let mut events = svc.subscribe();
        svc.on_ble_proximity(broadcast("AirPods Pro 3", 8));
        let Ok(PodStudioEvent::OpenLidPopup(ev)) = events.try_recv() else {
            panic!("expected the pop-up");
        };
        assert_eq!(ev.address, MAC, "must connect to the paired address");
        let case = svc.snapshot().aap.case;
        assert_eq!((case.level, case.cached), (Some(80), true));
    }

    #[test]
    fn notices_headphones_connected_without_stereo() {
        let mut audio = AudioStatus::default();
        assert!(lacks_output(&audio) && !lacks_stereo(&audio), "no card at all");
        audio.card_name = "bluez_card.X".into();
        assert!(!lacks_output(&audio));
        audio.active_profile = "headset-head-unit".into();
        assert!(lacks_stereo(&audio));
        // Using the headphone microphone on purpose is fine.
        audio.codecs.push(podstudio_core::state::CodecOption {
            profile: "a2dp-sink".into(),
            label: "AAC".into(),
        });
        assert!(!lacks_stereo(&audio));
    }

    #[test]
    fn repeated_broadcasts_do_not_rewrite_config() {
        let (_rt, svc) = service(false);
        svc.on_ble_proximity(broadcast("AirPods Pro 3", 8));
        let mut events = svc.subscribe();
        for _ in 0..50 {
            svc.on_ble_proximity(broadcast("AirPods Pro 3", 8));
        }
        assert!(events.try_recv().is_err(), "nothing changed, nothing to publish");
    }
}
