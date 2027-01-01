//! PodStudio on Windows: what's known about the headphones, and what to do with it.
//!
//! Without the driver there's battery, pop-up, connection, sound and media. With it, also
//! everything that's asked of the headphones themselves.

use crate::{audio, ble, components, config, devices, ipc, keys, kmdf_bridge, l2cap, notify, smtc, sound};
use podstudio_core::ble::OpenLidDetector;
use podstudio_core::returning::Returning;
use podstudio_core::sharing::Activity;
use podstudio_core::{
    AAPState, AppConfig, AudioStatus, BTDevice, BatteryInfo, BleProximityEvent, CachedBattery,
    DaemonCommand, DriverStatus, Failure, HotkeyConfig, Lang, MicTestProgress, PlatformFeatures,
    ProximityKeys, Reading, StateSnapshot, WindowsComponentsStatus, BROADCAST_MIN_RSSI,
    USUAL_PRESS_MODES,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::broadcast;

/// How often to look at the connection and the sound.
const POLL_INTERVAL: Duration = Duration::from_secs(2);
/// How often to look for headphones paired meanwhile, in case Windows doesn't say so.
const PAIRED_INTERVAL: Duration = Duration::from_secs(30);
/// Readings older than this are marked as cached/stale.
const FRESH_SECS: f64 = 150.0;
/// Connecting needs them closer than the pop-up does.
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
    /// The driver is running for the chosen headphones.
    driver_on: bool,
    components: WindowsComponentsStatus,
    /// Last battery seen per device: left, right, case.
    battery: HashMap<String, [Reading; 3]>,
    lid_detector: OpenLidDetector,
    returning: Returning,
    was_connected: bool,
    /// Apps paused when a bud came out, and when something started to record.
    paused: Vec<String>,
    mic_paused: Vec<String>,
    prev_in_ear: Option<u8>,
    mic_in_use: bool,
    warned_low_bat: bool,
    warned_low_case: bool,
}

impl SharedWinState {
    fn active(&self) -> Option<&BTDevice> {
        self.devices
            .iter()
            .find(|d| d.mac.eq_ignore_ascii_case(&self.cfg.preferred_mac))
            .or_else(|| self.devices.iter().find(|d| d.connected))
            .or_else(|| self.devices.first())
    }

    /// What to do with the media when the number of buds in the ears changes.
    fn on_ears(&mut self, count: u8) -> Option<Media> {
        let prev = self.prev_in_ear.replace(count)?;
        if count < prev {
            return Some(Media::PauseForEars);
        }
        if count == prev || self.paused.is_empty() {
            return None;
        }
        let apps = std::mem::take(&mut self.paused);
        if self.mic_in_use {
            // Not over a recording: when it ends.
            self.mic_paused.extend(apps);
            return None;
        }
        Some(Media::Resume(apps))
    }

    /// An app started or stopped recording with the headphones' microphone.
    fn on_mic(&mut self, in_use: bool, connected: bool) -> Option<Media> {
        if std::mem::replace(&mut self.mic_in_use, in_use) == in_use {
            return None;
        }
        if in_use {
            return self.cfg.pause_on_mic.then_some(Media::PauseForMic);
        }
        let apps = std::mem::take(&mut self.mic_paused);
        // Without the headphones, it would play on the speakers.
        (connected && !apps.is_empty()).then_some(Media::Resume(apps))
    }

    /// The level to warn about, if the case is low.
    fn low_case(&mut self, case: &BatteryInfo) -> Option<u8> {
        let level = case.level.filter(|_| case.available)?;
        let threshold = self.cfg.low_battery_warn;
        if case.charging || level > threshold.saturating_add(5) {
            self.warned_low_case = false;
        } else if level <= threshold && self.cfg.notifications && !self.warned_low_case {
            self.warned_low_case = true;
            return Some(level);
        }
        None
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

    /// Whose broadcast this is, and whether their keys prove it. Without keys there's only the
    /// model, and anyone can have the same.
    fn broadcast_owner(&self, ev: &BleProximityEvent) -> Option<(BTDevice, bool)> {
        let proven = |d: &&BTDevice| self.keys.get(&d.mac).is_some_and(|k| k.owns(&ev.address));
        if let Some(dev) = self.devices.iter().find(proven) {
            return Some((dev.clone(), true));
        }
        let guess = |d: &&BTDevice| !self.keys.contains_key(&d.mac) && d.matches_broadcast(ev);
        self.active()
            .filter(guess)
            .or_else(|| self.devices.iter().find(guess))
            .map(|d| (d.clone(), false))
    }

    /// Whether to connect them now: they were put on, near this computer and with nothing else
    /// using them. `genuine`: their keys prove that it's them. Anyone can broadcast the same
    /// model, and someone else's may be as near.
    fn should_connect(&mut self, mac: &str, ev: &BleProximityEvent, genuine: bool) -> bool {
        if !genuine {
            return false;
        }
        let now = now_ts();
        let due = self.returning.heard(mac, ev.is_worn(), ev.in_use, now)
            && !ev.in_use
            && ev.rssi >= WEAR_MIN_RSSI
            && self.cfg.connect_on_wear
            && !self.devices.iter().any(|d| d.connected);
        if due {
            self.returning.tried(mac, now);
        }
        due
    }
}

enum Media {
    PauseForEars,
    PauseForMic,
    /// Another device took the headphones: it waits for the user to press play again.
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
    /// Held while looking at the system, which several threads ask for.
    paired: Mutex<devices::Paired>,
    stop: Arc<AtomicBool>,
}

impl WindowsPodStudioService {
    fn build(cfg: AppConfig) -> Arc<Self> {
        let (events, _) = broadcast::channel(128);
        let head = Arc::new(sound::Head::default());
        if head.follow(components::is_apo_registered()) {
            head.apply(&cfg.eq, cfg.spatial);
        }

        let mut battery: HashMap<String, [Reading; 3]> = HashMap::new();
        for (mac, c) in &cfg.case_battery_cache {
            let entry = battery.entry(mac.clone()).or_default();
            entry[2] = Reading {
                info: BatteryInfo::from_percent(c.level, false),
                ts: c.ts,
            };
        }

        let shared = Arc::new(Mutex::new(SharedWinState {
            cfg,
            keys: keys::load(),
            devices: Vec::new(),
            audio: AudioStatus::default(),
            aap_state: AAPState::default(),
            driver_on: false,
            components: WindowsComponentsStatus::default(),
            battery,
            lid_detector: OpenLidDetector::new(BROADCAST_MIN_RSSI, 8.0),
            returning: Returning::default(),
            was_connected: false,
            paused: Vec::new(),
            mic_paused: Vec::new(),
            prev_in_ear: None,
            mic_in_use: false,
            warned_low_bat: false,
            warned_low_case: false,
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
            paired: Mutex::default(),
            stop: Arc::new(AtomicBool::new(false)),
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
        let svc = Self::build(config::load_config());
        notify::register();

        let on_ble = svc.clone();
        if let Err(err) = ble::start_ble_watcher(move |ev| on_ble.on_ble_event(ev)) {
            eprintln!("[bluetooth] can't listen to broadcasts: {err}");
        }

        let (wake, woken) = mpsc::sync_channel(1);
        let _ = devices::start_device_watcher(move || {
            let _ = wake.try_send(());
        });
        let poll = svc.clone();
        std::thread::spawn(move || {
            let mut searched: Option<Instant> = None;
            while !poll.stop.load(Ordering::Relaxed) {
                let search = searched.is_none_or(|at| at.elapsed() > PAIRED_INTERVAL);
                if search {
                    searched = Some(Instant::now());
                }
                poll.look(search);
                match woken.recv_timeout(POLL_INTERVAL) {
                    Ok(()) => {
                        // They come in groups: one look is enough for all.
                        std::thread::sleep(Duration::from_millis(200));
                        while woken.try_recv().is_ok() {}
                        searched = None;
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    // Nobody is watching: only the time counts.
                    Err(mpsc::RecvTimeoutError::Disconnected) => std::thread::sleep(POLL_INTERVAL),
                }
            }
        });

        // The `podstudio` command.
        let svc_ipc = svc.clone();
        let stop_ipc = svc.stop.clone();
        rt_handle.spawn(async move {
            ipc::serve_pipe(stop_ipc, move |req| {
                let s = svc_ipc.clone();
                async move { s.answer(req).await }
            })
            .await;
        });

        svc
    }

    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.aap.lock().unwrap().stop();
        // Otherwise it would go on sounding like that without the app.
        self.head.leave();
        let _ = fs::remove_file(config::state_file());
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
        // For `podstudio status`.
        let dir = config::runtime_dir();
        if fs::create_dir_all(&dir).is_ok() {
            let mut state = json!(snap);
            hide_heart(&mut state);
            if let Ok(raw) = serde_json::to_string(&state) {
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

    /// Looks at the connection, the sound and the components. `search` looks for newly paired
    /// headphones too, which takes longer.
    fn look(&self, search: bool) {
        let mut paired = self.paired.lock().unwrap();
        let found = paired.list(search);
        let key = |list: &[BTDevice]| -> Vec<(String, String, bool)> {
            list.iter().map(|d| (d.mac.clone(), d.name.clone(), d.connected)).collect()
        };
        let (active, mut changed) = {
            let mut s = self.shared.lock().unwrap();
            let changed = found.as_ref().is_some_and(|list| key(list) != key(&s.devices));
            if let Some(list) = found {
                s.devices = list;
            }
            (s.active().cloned(), changed)
        };
        let connected = active.as_ref().is_some_and(|d| d.connected);
        let (mac, name) =
            active.as_ref().map(|d| (d.mac.clone(), d.display_name())).unwrap_or_default();

        // Nothing is locked while the system answers.
        let audio = audio::get_audio_status(&mac, &name);
        let driver_on = !mac.is_empty() && kmdf_bridge::is_driver_on(&mac);
        let output = match audio.sink_name.as_str() {
            "" if !mac.is_empty() => audio::output_of(&mac, &name),
            sink => sink.to_string(),
        };
        let components = components::status(&output, driver_on);
        let sound_is_new = self.head.follow(components.apo_installed);
        let plays = connected && audio::is_in_use(&audio.sink_name);
        let mic_in_use = connected
            && !self.mic_test_running.load(Ordering::Relaxed)
            && audio::is_in_use(&audio.source_name);

        let (media, follow) = {
            let mut s = self.shared.lock().unwrap();
            changed |= audio != s.audio
                || driver_on != s.driver_on
                || components != s.components
                || mic_in_use != s.mic_in_use;
            s.audio = audio;
            s.driver_on = driver_on;
            s.components = components;
            if sound_is_new {
                self.head.apply(&s.cfg.eq, s.cfg.spatial);
            }
            let media = s.on_mic(mic_in_use, connected);
            if connected && !s.was_connected {
                s.returning.arrived(&mac, now_ts());
                s.warned_low_bat = false;
            } else if !connected && s.was_connected {
                // Windows doesn't say why they left. If it was on purpose, they'd come right
                // back: they have to be taken off first.
                s.returning.left(&mac, false, now_ts());
            }
            s.was_connected = connected;
            if !connected {
                s.prev_in_ear = None;
                s.paused.clear();
                s.mic_paused.clear();
                s.aap_state = AAPState::default();
            }
            (media, s.cfg.spatial.enabled && s.cfg.spatial.follow && plays)
        };
        if let Some(media) = media {
            self.media(media);
        }

        {
            let mut aap = self.aap.lock().unwrap();
            match &active {
                Some(dev) if connected && driver_on => {
                    if aap.mac() != Some(dev.mac.as_str()) {
                        aap.start(&dev.mac, dev.capabilities.requires_off_mode_unlock);
                    }
                    aap.set_activity(if mic_in_use {
                        Activity::CALL
                    } else if plays {
                        Activity::MEDIA
                    } else {
                        Activity::IDLE
                    });
                    // Measuring where the head points takes battery: only while it's of use.
                    aap.follow_for_sound(follow);
                }
                _ if aap.mac().is_some() => aap.stop(),
                _ => {}
            }
        }

        if changed {
            self.publish();
        }
    }

    /// Pauses or resumes apps. On its own: some take a while to answer.
    fn media(&self, what: Media) {
        let shared = self.shared.clone();
        std::thread::spawn(move || match what {
            Media::Resume(apps) => {
                smtc::resume_sessions(&apps);
            }
            Media::Pause => {
                smtc::pause_playing_sessions();
            }
            Media::PauseForEars | Media::PauseForMic => {
                let apps = smtc::pause_playing_sessions();
                if apps.is_empty() {
                    return;
                }
                let mut s = shared.lock().unwrap();
                if matches!(what, Media::PauseForEars) {
                    s.paused = apps;
                } else if s.mic_in_use {
                    s.mic_paused = apps;
                } else {
                    // The recording ended in the meantime.
                    drop(s);
                    smtc::resume_sessions(&apps);
                }
            }
        });
    }

    fn on_aap_state(&self, st: AAPState) {
        let mut media = Vec::new();
        let mut warnings = Vec::new();
        let mut opened = None;
        {
            let mut s = self.shared.lock().unwrap();
            let active = s.active().cloned();
            if let Some(dev) = &active {
                s.take_battery(&dev.mac, [&st.left, &st.right, &st.case], [true; 3]);
                let threshold = s.cfg.low_battery_warn;
                if let Some(level) = st.min_bud_battery().filter(|_| s.cfg.notifications) {
                    if level > threshold.saturating_add(5) {
                        s.warned_low_bat = false;
                    } else if level <= threshold
                        && !s.warned_low_bat
                        && !(st.left.charging && st.right.charging)
                    {
                        s.warned_low_bat = true;
                        warnings.push((dev.display_name(), Lang::system().low_battery(level)));
                    }
                }
                if let Some(level) = s.low_case(&st.case) {
                    warnings.push((dev.display_name(), Lang::system().low_case(level)));
                }
            }
            if st.sharing.lost > s.aap_state.sharing.lost {
                s.paused.clear();
                s.mic_paused.clear();
                media.push(Media::Pause);
            }
            if s.cfg.auto_pause && st.ear_data_received {
                media.extend(s.on_ears(st.in_ear_count()));
            }
            // The case reports its battery only while it's open.
            if st.case.available
                && !s.aap_state.case.available
                && s.lid_detector.trigger(now_ts())
                && s.cfg.ble_open_lid_popup
            {
                opened = active;
            }
            s.aap_state = st;
        }
        for what in media {
            self.media(what);
        }
        for (title, body) in warnings {
            notify::send_toast(&title, &body);
        }
        if let Some(dev) = opened {
            self.popup(&dev);
        }
        self.publish();
    }

    /// Shows the battery pop-up with the best there is.
    fn popup(&self, dev: &BTDevice) {
        let st = self.snapshot().aap;
        let _ = self.events.send(PodStudioWinEvent::OpenLidPopup(BleProximityEvent {
            address: dev.mac.clone(),
            product_id: u16::from_str_radix(dev.product_id.trim_start_matches("0x"), 16)
                .unwrap_or(0),
            model_name: dev.model_name.clone(),
            asset_key: dev.asset_key.clone(),
            form_factor: dev.form_factor,
            left: st.left,
            right: st.right,
            case_bat: st.case,
            lid_open: true,
            connected: dev.connected,
            timestamp: now_ts(),
            ..Default::default()
        }));
    }

    /// Handles a nearby broadcast. Only the user's own headphones count: everyone's broadcast
    /// the same way.
    pub(crate) fn on_ble_event(self: &Arc<Self>, mut ev: BleProximityEvent) {
        let (changed, popup, media, connect, low_case) = {
            let mut s = self.shared.lock().unwrap();
            let Some((dev, proven)) = s.broadcast_owner(&ev) else {
                return;
            };
            let exact = s.keys.get(&dev.mac).map_or([false; 3], |k| ev.unlock(k));

            let (mut changed, mut media, mut connect, mut low_case) = (false, None, None, None);
            // With the driver, they say it themselves and better.
            if !(dev.connected && s.aap_state.aap_connected) {
                changed = s.take_battery(&dev.mac, [&ev.left, &ev.right, &ev.case_bat], exact);
                low_case = s.low_case(&ev.case_bat).map(|level| (dev.display_name(), level));
                // Someone else's of the same model, across the room, don't pause anything.
                let near = proven || ev.rssi >= WEAR_MIN_RSSI;
                if s.cfg.auto_pause && dev.connected && near {
                    media = s.on_ears(u8::from(ev.left_in_ear) + u8::from(ev.right_in_ear));
                }
            }
            let genuine = proven && (exact[0] || exact[1]);
            if !dev.connected
                && !self.connecting.load(Ordering::Relaxed)
                && s.should_connect(&dev.mac, &ev, genuine)
            {
                connect = Some(dev.mac.clone());
            }

            // The broadcast's address is random: what follows needs the paired one.
            ev.address = dev.mac.clone();
            ev.connected = dev.connected;
            // The best there is of each part, not only what this broadcast says.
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
            (changed, popup, media, connect, low_case)
        };

        if let Some(media) = media {
            self.media(media);
        }
        if let Some((name, level)) = low_case {
            notify::send_toast(&name, &Lang::system().low_case(level));
        }
        if let Some(mac) = connect {
            let me = self.clone();
            std::thread::spawn(move || me.run(DaemonCommand::Connect { mac: Some(mac) }));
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

        aap.mic_in_use = s.mic_in_use;

        let driver_status = if s.driver_on {
            DriverStatus::WindowsKmdfActive
        } else {
            DriverStatus::WindowsBleOnly
        };

        StateSnapshot {
            timestamp: now,
            platform: "windows".into(),
            driver_status,
            features: PlatformFeatures {
                controls: s.driver_on,
                connect: true,
                microphone: true,
                codec: false,
                equalizer: s.components.apo_attached,
                nearby: true,
                can_enable_nearby: false,
                sharing: None,
                notifications: true,
                beta: true,
            },
            config: s.cfg.clone(),
            devices: s.devices.clone(),
            active_mac: device.as_ref().map(|d| d.mac.clone()).unwrap_or_default(),
            device,
            audio: s.audio.clone(),
            aap,
            ble_proximity: None,
            packet_log: self.packet_log.last(40),
            windows_components: Some(s.components.clone()),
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

    /// Answers another program.
    async fn answer(self: &Arc<Self>, req: Value) -> Value {
        let mut out = match req["action"].as_str() {
            Some("toggle_popover") => {
                self.toggle_window();
                json!({ "ok": true })
            }
            Some("open_popover") => {
                self.open_window();
                json!({ "ok": true })
            }
            Some("show_popup") => match self.snapshot().device {
                Some(dev) => {
                    self.popup(&dev);
                    json!({ "ok": true })
                }
                None => Failure::NoDevice.to_json(),
            },
            _ => match serde_json::from_value::<DaemonCommand>(req) {
                // Only whoever is looking at the app measures.
                Ok(DaemonCommand::SetHeartRate { .. }) => self.reply(Err(Failure::Unsupported)),
                Ok(cmd) => self.execute(cmd).await,
                Err(e) => json!({ "ok": false, "error": e.to_string() }),
            },
        };
        if let Some(state) = out.get_mut("state") {
            hide_heart(state);
        }
        out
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

    /// Runs a command. Windows and the headphones may take a while to answer.
    pub async fn execute(self: &Arc<Self>, cmd: DaemonCommand) -> Value {
        let me = self.clone();
        tokio::task::spawn_blocking(move || me.run(cmd))
            .await
            .unwrap_or_else(|_| json!({ "ok": false }))
    }

    /// Asks the headphones for something.
    fn tell(&self, ask: impl FnOnce(&l2cap::WinL2capAapClient) -> bool) -> Value {
        let ok = ask(&self.aap.lock().unwrap());
        self.reply(ok.then_some(()).ok_or(Failure::NotReady))
    }

    /// Looks again at what a command changed.
    fn after(&self, ok: bool, otherwise: Failure) -> Value {
        self.look(false);
        self.reply(ok.then_some(()).ok_or(otherwise))
    }

    fn run(&self, cmd: DaemonCommand) -> Value {
        let (dev, audio_now, cfg) = {
            let s = self.shared.lock().unwrap();
            (s.active().cloned(), s.audio.clone(), s.cfg.clone())
        };
        let active_mac = dev.as_ref().map(|d| d.mac.clone());
        let name_of = |mac: &str| {
            let s = self.shared.lock().unwrap();
            s.devices.iter().find(|d| d.mac == mac).map(|d| d.display_name()).unwrap_or_default()
        };
        let output = || {
            let (mac, name) =
                dev.as_ref().map(|d| (d.mac.clone(), d.display_name())).unwrap_or_default();
            match audio_now.sink_name.as_str() {
                "" if !mac.is_empty() => audio::output_of(&mac, &name),
                sink => sink.to_string(),
            }
        };
        let mic = || {
            if audio_now.mic_on_headphones && !audio_now.source_name.is_empty() {
                audio_now.source_name.clone()
            } else {
                audio_now.default_source.clone()
            }
        };

        match cmd {
            DaemonCommand::GetState => self.reply(Ok(())),
            DaemonCommand::Refresh => {
                self.look(true);
                self.reply(Ok(()))
            }
            DaemonCommand::SelectDevice { mac } => {
                {
                    let mut s = self.shared.lock().unwrap();
                    s.cfg.preferred_mac = mac.to_ascii_uppercase();
                    s.prev_in_ear = None;
                    config::save_config(&s.cfg);
                }
                self.aap.lock().unwrap().stop();
                self.shared.lock().unwrap().aap_state = AAPState::default();
                self.look(true);
                self.reply(Ok(()))
            }
            DaemonCommand::Connect { mac } => {
                let Some(mac) = mac.or(active_mac) else {
                    return self.reply(Err(Failure::NoDevice));
                };
                if self.connecting.swap(true, Ordering::AcqRel) {
                    return self.reply(Ok(()));
                }
                let done = devices::connect_device(&mac, &name_of(&mac));
                self.connecting.store(false, Ordering::Release);
                if let Err(err) = &done {
                    eprintln!("[bluetooth] {err}");
                }
                self.after(done.is_ok(), Failure::ConnectFailed)
            }
            DaemonCommand::Disconnect { mac } => {
                let Some(mac) = mac.or(active_mac) else {
                    return self.reply(Err(Failure::NoDevice));
                };
                // Put on, they'd connect again right away.
                self.shared.lock().unwrap().returning.left(&mac, false, now_ts());
                self.aap.lock().unwrap().stop();
                let done = devices::disconnect_device(&mac, &name_of(&mac));
                self.after(done.is_ok(), Failure::ConnectFailed)
            }

            // What's asked of the headphones, through the driver.
            DaemonCommand::SetMode { mode } => self.tell(|aap| aap.set_listening_mode(mode)),
            DaemonCommand::CycleMode => {
                let mask = active_mac
                    .and_then(|mac| cfg.press_modes.get(&mac).copied())
                    .unwrap_or(USUAL_PRESS_MODES);
                let next = self.aap.lock().unwrap().cycle_listening_mode(mask);
                if let (Some(mode), Some(dev), true) = (next, &dev, cfg.notifications) {
                    notify::send_toast(&dev.display_name(), Lang::system().mode(mode));
                }
                let mut out = self.reply(next.map(|_| ()).ok_or(Failure::NotReady));
                if let Some(mode) = next {
                    out["mode"] = json!(mode);
                }
                out
            }
            DaemonCommand::SetPressModes { mask } => {
                let mask = mask & 0x0F;
                if mask.count_ones() < 2 {
                    return self.reply(Err(Failure::InvalidValue));
                }
                let ok = self.aap.lock().unwrap().set_press_modes(mask);
                match active_mac.filter(|_| ok) {
                    Some(mac) => self.update_config(|cfg| {
                        cfg.press_modes.insert(mac, mask);
                    }),
                    None => self.reply(Err(Failure::NotReady)),
                }
            }
            DaemonCommand::SetAdaptiveStrength { value } => {
                self.tell(|aap| aap.set_auto_anc_strength(value))
            }
            DaemonCommand::SetChimeVolume { value } => self.tell(|aap| aap.set_chime_volume(value)),
            DaemonCommand::SetConversation { enabled } => {
                self.tell(|aap| aap.set_conversation_detect(enabled))
            }
            DaemonCommand::SetAdaptiveVolume { enabled } => {
                self.tell(|aap| aap.set_adaptive_volume(enabled))
            }
            DaemonCommand::SetOneBudAnc { enabled } => self.tell(|aap| aap.set_one_bud_anc(enabled)),
            DaemonCommand::SetMicMode { mode } => self.tell(|aap| aap.set_mic_mode(mode)),
            DaemonCommand::SetCrownDirection { direction } => {
                self.tell(|aap| aap.set_crown_direction(direction))
            }
            DaemonCommand::RenameDevice { name } => self.tell(|aap| aap.rename_device(&name)),
            DaemonCommand::SetHeadTracking { enabled } => {
                self.tell(|aap| aap.set_head_tracking(enabled))
            }
            DaemonCommand::SetHeartRate { enabled } => self.tell(|aap| aap.set_heart_rate(enabled)),
            DaemonCommand::SetOpenTrack { enabled, target } => {
                let target = target.unwrap_or(cfg.opentrack_target);
                if !self.aap.lock().unwrap().set_opentrack(enabled, Some(&target)) {
                    return self.reply(Err(Failure::InvalidValue));
                }
                self.update_config(|cfg| cfg.opentrack_target = target)
            }

            // Spatial Audio and the equalizer, in Windows' own audio engine.
            DaemonCommand::SetEq { config: eq } => {
                let ok = self.head.apply(&eq, cfg.spatial);
                let out = self.update_config(|cfg| cfg.eq = eq);
                if ok { out } else { self.reply(Err(Failure::EqFailed)) }
            }
            DaemonCommand::SetSpatial { enabled, follow } => {
                let mut spatial = cfg.spatial;
                spatial.enabled = enabled.unwrap_or(spatial.enabled);
                spatial.follow = follow.unwrap_or(spatial.follow);
                let ok = self.head.apply(&cfg.eq, spatial);
                self.update_config(|cfg| cfg.spatial = spatial);
                self.after(ok, Failure::SpatialFailed)
            }

            DaemonCommand::SetDefaultSink => {
                let ok = audio::set_default_endpoint(&audio_now.sink_name);
                self.after(ok, Failure::AudioFailed)
            }
            DaemonCommand::SetVolume { value } => {
                let ok = audio::set_master_volume(&audio_now.sink_name, value);
                if ok {
                    self.shared.lock().unwrap().audio.volume_pct = value.min(100);
                    self.publish();
                }
                self.reply(ok.then_some(()).ok_or(Failure::AudioFailed))
            }
            DaemonCommand::ToggleMute => {
                let ok = audio::toggle_master_mute(&audio_now.sink_name);
                self.after(ok, Failure::AudioFailed)
            }
            DaemonCommand::SetMicTarget { target } => {
                let endpoint = if target == "airpods" {
                    &audio_now.source_name
                } else {
                    &audio_now.laptop_source_name
                };
                self.after(audio::set_default_endpoint(endpoint), Failure::MicFailed)
            }
            DaemonCommand::SetMicVolume { value } => {
                self.after(audio::set_mic_volume(&mic(), value), Failure::MicFailed)
            }
            DaemonCommand::ToggleMicMute => {
                self.after(audio::toggle_mic_mute(&mic()), Failure::MicFailed)
            }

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
                self.after(config::set_autostart(enabled), Failure::SystemFailed)
            }
            DaemonCommand::SetHotkeys { hotkeys } => {
                let out = self.update_config(|cfg| cfg.hotkeys = hotkeys.clone());
                let _ = self.events.send(PodStudioWinEvent::HotkeysChanged(hotkeys));
                out
            }
            // These open a window of their own, and go on after answering.
            DaemonCommand::InstallWindowsDriver => {
                self.after(components::install_driver(), Failure::SystemFailed)
            }
            DaemonCommand::UninstallWindowsDriver => {
                self.after(components::uninstall_driver(), Failure::SystemFailed)
            }
            DaemonCommand::InstallWindowsApo => {
                self.after(components::install_apo(&output()), Failure::SystemFailed)
            }
            DaemonCommand::UninstallWindowsApo => {
                self.after(components::uninstall_apo(), Failure::SystemFailed)
            }

            // Codecs are Windows' business. The rest needs the computer to introduce itself as
            // Apple's, which hasn't been done on Windows yet: see `tools/windows-sdp-poc`.
            DaemonCommand::SetCodec { .. }
            | DaemonCommand::SetAntiHfp { .. }
            | DaemonCommand::EnableLowEnergy
            | DaemonCommand::SetSharing { .. }
            | DaemonCommand::PairAgain
            | DaemonCommand::GetLoudSounds
            | DaemonCommand::SetLoudSounds { .. }
            | DaemonCommand::GetTransparency
            | DaemonCommand::SetTransparency { .. } => self.reply(Err(Failure::Unsupported)),
        }
    }
}

/// The heart rate stays in the app: other programs get the state without it.
fn hide_heart(state: &mut Value) {
    state["aap"]["heart"] = json!(podstudio_core::heart::HeartRate::default());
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

    #[test]
    fn heart_rate_stays_in_the_app() {
        let svc = service(true);
        svc.shared.lock().unwrap().aap_state.heart.bpm = Some(72);
        let rt = tokio::runtime::Builder::new_current_thread().build().unwrap();
        let out = rt.block_on(svc.answer(json!({ "action": "get_state" })));
        assert_eq!(out["ok"], true);
        assert!(out["state"]["aap"]["heart"]["bpm"].is_null());
        assert_eq!(svc.snapshot().aap.heart.bpm, Some(72));
        let ask = json!({ "action": "set_heart_rate", "enabled": true });
        assert_eq!(rt.block_on(svc.answer(ask))["code"], "unsupported");
    }

    #[test]
    fn disconnecting_them_on_purpose_lasts() {
        let svc = service(false);
        let worn = broadcast("AirPods Pro 3");
        {
            let mut s = svc.shared.lock().unwrap();
            s.returning.arrived("AA:BB:CC:DD:EE:03", now_ts());
            s.returning.left("AA:BB:CC:DD:EE:03", false, now_ts());
            assert!(!s.returning.heard("AA:BB:CC:DD:EE:03", worn.is_worn(), false, now_ts()));
        }
        svc.on_ble_event(worn);
        assert!(!svc.connecting.load(Ordering::Relaxed));
    }

    #[test]
    fn only_their_own_connect_by_themselves() {
        let svc = service(false);
        let mut s = svc.shared.lock().unwrap();
        let mac = "AA:BB:CC:DD:EE:03";
        let mut ev = broadcast("AirPods Pro 3");
        (ev.left_in_ear, ev.right_in_ear) = (false, false);
        assert!(!s.should_connect(mac, &ev, true), "in the case");
        (ev.left_in_ear, ev.right_in_ear) = (true, true);
        // The same model on someone else, as near. It doesn't count as having put them on.
        assert!(!s.should_connect(mac, &ev, false));
        assert!(s.should_connect(mac, &ev, true));
        assert!(!s.should_connect(mac, &ev, true), "once is enough");
    }

    #[test]
    fn recordings_and_ears_take_turns() {
        let svc = service(true);
        let mut s = svc.shared.lock().unwrap();
        assert!(s.on_ears(2).is_none());
        assert!(matches!(s.on_ears(1), Some(Media::PauseForEars)));
        s.paused = vec!["music".into()];
        assert!(matches!(s.on_mic(true, true), Some(Media::PauseForMic)));
        // Back in the ear during a call: it waits.
        assert!(s.on_ears(2).is_none());
        assert!(matches!(s.on_mic(false, true), Some(Media::Resume(apps)) if apps == ["music"]));
    }
}
