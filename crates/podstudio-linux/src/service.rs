//! Unified async orchestrator for PodStudio on Linux.
//!
//! Combines zero-polling BlueZ D-Bus signals, Apple Continuity BLE `0x004C` proximity
//! detection, native L2CAP `PSM 0x1001` AAP transport, PipeWire audio control, MPRIS2
//! auto-pause/resume, Unix socket IPC (for `podstudio-cli` / Waybar), and live broadcast events.

use crate::att;
use crate::away::{self, Away};
use crate::attention::{Attention, Listen};
use crate::returning::{Left, Returning};
use crate::audio;
use crate::bluez::{self, BluezSignal, Scanner};
use crate::config;
use crate::eq::{self, Equalizer};
use crate::keys::{self, Keyring};
use crate::l2cap::{L2capAapClient, PacketLog};
use crate::mic;
use crate::mpris;
use crate::panels;
use crate::spatial::Spatial;
use crate::system_battery;
use podstudio_core::ble::OpenLidDetector;
use podstudio_core::sharing::Activity;
use podstudio_core::transparency::Transparency;
use podstudio_core::{
    AAPState, AppConfig, AudioStatus, BTDevice, BatteryInfo, BleProximityEvent, CachedBattery,
    DaemonCommand, DriverStatus, Failure, Lang, Panel, PlatformFeatures, ProximityKeys, Reading,
    StateSnapshot,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, Weak};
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
    /// A desktop panel shows the headphones, so the tray icon would repeat it.
    PanelInUse(bool),
}

/// Weakest signal (dBm) to connect when they're put on. The head gets in the way, so it's
/// lower than for a case on the desk, but still about the same room.
const WEAR_MIN_RSSI: i16 = -80;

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
    /// When the headphones in use connected.
    connected_at: f64,
    warned_low_bat: bool,
    warned_low_case: bool,
    /// Last battery seen per device: left, right, case. The case is remembered between runs.
    last_battery: HashMap<String, [Reading; 3]>,
    /// The headphones' own keys, to know which broadcasts are theirs and read exact levels.
    keys: Keyring,
    /// Whether broadcasts can be heard, and if not, whether that can be fixed from here.
    low_energy: bool,
    can_enable_low_energy: bool,
    returning: Returning,
    /// Why each device disconnected, until it's dealt with.
    left: HashMap<String, Left>,
    /// The headphones that were here when the computer went to sleep, and until when a
    /// disconnection is due to that.
    slept_with: Option<String>,
    sleep_until: f64,
    attention: Attention,
    /// This computer says it's made by Apple, so the headphones can be shared.
    apple: bool,
    can_change_settings: bool,
    /// Disconnected from the app: they stay away until they're wanted here.
    sent_away: bool,
    /// The last broadcast that was surely theirs, with their paired address.
    last_genuine: Option<BleProximityEvent>,
    /// Something plays on this computer, wherever it sounds.
    playing: bool,
    /// The last players that sounded on them, and when they did.
    sounded: (Vec<String>, f64),
    /// What went quiet because they went out of reach, and when.
    interrupted: Option<(Vec<String>, f64)>,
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

/// The system takes about this long to pause what sounded on headphones that disappear.
const SETTLES: f64 = 4.0;
/// Coming back later than this, the music is no longer what the user was at.
const BRIEF_ABSENCE: f64 = 300.0;
/// A connection that lasts this long is no longer at the edge of their reach.
const HOLDS: f64 = 30.0;

impl SharedState {
    /// Keeps the case level for next time. Writes to disk only when it moves, or now and
    /// then to keep its time.
    fn remember_case(&mut self, mac: &str, level: u8) {
        let now = now_ts();
        let known = self.cfg.case_battery_cache.get(mac);
        if known.is_some_and(|c| c.level == level && now - c.ts < 600.0) {
            return;
        }
        let cached = CachedBattery { level, ts: now };
        self.cfg.case_battery_cache.insert(mac.to_string(), cached);
        config::save_config(&self.cfg);
    }

    /// Takes new levels (left, right, case) of one device. True if there's something to show.
    fn take_battery(&mut self, mac: &str, new: [&BatteryInfo; 3], exact: [bool; 3]) -> bool {
        let now = now_ts();
        let known = self.last_battery.entry(mac.to_string()).or_default();
        let mut changed = false;
        for ((reading, new), exact) in known.iter_mut().zip(new).zip(exact) {
            changed |= reading.take(new, exact, now);
        }
        let case = known[2].info.level.filter(|_| new[2].available);
        if let Some(level) = case {
            self.remember_case(mac, level);
        }
        changed
    }

    /// The case level to warn about, once each time it runs low.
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

    /// Whose broadcast this is, and whether their keys prove it. Without keys there's only
    /// the model, and anyone can have the same. A paired address isn't proof either: anyone
    /// can send one.
    fn broadcast_owner(&self, ev: &BleProximityEvent) -> Option<(BTDevice, bool)> {
        let proven = |d: &&BTDevice| self.keys.get(&d.mac).is_some_and(|k| k.owns(&ev.address));
        if let Some(dev) = self.devices.iter().find(proven) {
            return Some((dev.clone(), true));
        }
        let guess = |d: &&BTDevice| {
            d.mac.eq_ignore_ascii_case(&ev.address)
                || (!self.keys.contains_key(&d.mac) && d.matches_broadcast(ev))
        };
        LinuxPodStudioService::pick_device(&self.devices, &self.active_mac)
            .filter(guess)
            .or_else(|| self.devices.iter().find(guess))
            .map(|d| (d.clone(), false))
    }

    /// Whether to connect them now: they were put on, or are back with their owner, near this
    /// computer and with nothing else using them.
    fn should_connect(&mut self, mac: &str, ev: &BleProximityEvent) -> bool {
        let now = now_ts();
        let due = self.returning.heard(mac, ev.is_worn(), now)
            // Joining while something plays here would take them from the other device, and
            // while it plays there, there's no hurry.
            && (!ev.in_use
                || (self.apple && !self.sent_away && !self.playing && !ev.plays && has_room(ev)))
            && ev.rssi >= WEAR_MIN_RSSI
            && self.cfg.connect_on_wear
            && !self.devices.iter().any(|d| d.connected);
        if due {
            self.returning.tried(mac, now);
        }
        due
    }

    /// They disconnected: whether to bring them back when they're near, or only once they've
    /// been taken off.
    fn on_left(&mut self, mac: &str, why: Option<Left>) {
        let asleep = now_ts() < self.sleep_until;
        if why == Some(Left::Dismissed) && !asleep {
            self.sent_away = true;
        }
        // Shared ones sometimes let go of a device when a bud comes out, or when a third one
        // comes along. Otherwise, another device took them.
        let expected = !self.sent_away && (asleep || why == Some(Left::Lost) || self.apple);
        self.returning.left(mac, expected);
    }

    /// The computer is going to sleep, or just woke up.
    fn on_sleep(&mut self, asleep: bool) {
        if asleep {
            self.slept_with = self.devices.iter().find(|d| d.connected).map(|d| d.mac.clone());
            self.sleep_until = f64::MAX;
        } else {
            // It may take a while to notice that they're gone.
            self.sleep_until = now_ts() + 30.0;
            if let Some(mac) = self.slept_with.take() {
                if !self.devices.iter().any(|d| d.connected) {
                    self.returning.left(&mac, true);
                }
            }
        }
    }

    /// The headphones to bring here when something starts playing: shared ones, being worn,
    /// that aren't here yet.
    fn wanted_here(&mut self) -> Option<String> {
        let ev = self.last_genuine.as_ref()?;
        let mac = ev.address.clone();
        let due = self.apple
            && !self.devices.iter().any(|d| d.connected)
            && self.returning.is_worn(&mac)
            && has_room(ev)
            && now_ts() - ev.timestamp < 600.0;
        due.then(|| {
            self.returning.tried(&mac, now_ts());
            mac
        })
    }

    /// Who plays here now.
    fn on_players(&mut self, players: &[String], now: f64) {
        if self.playing && (players.is_empty() || !self.audio.is_default_sink) {
            self.sounded.1 = self.sounded.1.min(now);
        }
        self.playing = !players.is_empty();
        if !self.playing {
            return;
        }
        if self.audio.is_default_sink {
            self.sounded = (players.to_vec(), f64::MAX);
        } else if self.interrupted.as_ref().is_some_and(|(_, at)| now - at > SETTLES) {
            // It went on without them, or the user started something else.
            self.interrupted = None;
        }
    }

    /// They went out of reach: what was sounding on them goes on when they're back.
    fn on_lost_sound(&mut self, now: f64) {
        let (players, last) = std::mem::take(&mut self.sounded);
        if self.cfg.auto_pause && now - last < SETTLES {
            self.interrupted = Some((players, now));
        }
    }

    /// Whether they were last heard from far away. Bluetooth joins them again as soon as it
    /// can, which is often still at the edge.
    fn is_far(&self, now: f64) -> bool {
        self.ble_proximity.as_ref().is_some_and(|ev| {
            ev.address.eq_ignore_ascii_case(&self.active_mac)
                && ev.rssi < WEAR_MIN_RSSI
                && now - ev.timestamp < HOLDS
        })
    }

    /// What to play again, once they're back on, near, and nobody else has them.
    fn take_interrupted(&mut self, now: f64) -> Vec<String> {
        let Some((_, at)) = &self.interrupted else { return Vec::new() };
        let st = &self.aap_state;
        // Another device having them means that the user went on with that one.
        let taken = st.sharing.busy || st.sharing.elsewhere;
        if now - at > BRIEF_ABSENCE || taken || (self.playing && now - at > SETTLES) {
            self.interrupted = None;
            return Vec::new();
        }
        let on = self.audio.is_default_sink && st.ear_data_received && st.in_ear_count() > 0;
        if !on || self.playing || self.is_far(now) {
            return Vec::new();
        }
        self.interrupted.take().map(|(players, _)| players).unwrap_or_default()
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

/// One other device has them, and it isn't in a call: this computer can join.
fn has_room(ev: &BleProximityEvent) -> bool {
    ev.hosts <= 1 && !ev.in_call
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
    spatial: Spatial,
    mic_test_running: AtomicBool,
    /// Held while changing profile, output or microphone: two changes at once get mixed up.
    audio_lock: Arc<tokio::sync::Mutex<()>>,
    /// Counts microphone choices, so that only the last of several quick ones runs.
    mic_choice: AtomicU64,
    connecting: AtomicBool,
    /// Bluetooth changed: ask for the broadcasts again.
    scanner_stale: AtomicBool,
    /// The headphones did something: no need to wait for the next turn.
    look_closely: tokio::sync::Notify,
    att_lock: tokio::sync::Mutex<()>,
    /// Something may have started or stopped playing here.
    playing_changed: tokio::sync::Notify,
    /// Whose turn it is may have changed. The other end is for `mind_output`.
    turn_changed: mpsc::Sender<()>,
    turns: Mutex<Option<mpsc::Receiver<()>>>,
    events: broadcast::Sender<PodStudioEvent>,
    /// What desktop panels show, as JSON.
    panel: watch::Sender<String>,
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

fn notify_low_case(rt: &tokio::runtime::Handle, dev: &BTDevice, level: u8) {
    let name = dev.display_name();
    rt.spawn(async move {
        mpris::notify(&name, &Lang::system().low_case(level)).await;
    });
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
        connected: true,
        timestamp: now,
        ..Default::default()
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

/// AirPods Pro 3 were seen to hang up after half a minute on computers that look like Apple's when
/// they're spoken to before their sound is up. Some never get sound here, so not for long.
fn waits_for_sound(audio: &AudioStatus, connected_for: f64) -> bool {
    (lacks_output(audio) || lacks_stereo(audio)) && (0.0..10.0).contains(&connected_for)
}

impl LinuxPodStudioService {
    /// The service's state, without any background task.
    fn build(cfg: AppConfig, rt_handle: tokio::runtime::Handle) -> Arc<Self> {
        let active_mac = cfg.preferred_mac.clone();
        let (events, _) = broadcast::channel(128);
        let (turn_changed, turns) = mpsc::channel();
        let last_battery = cfg
            .case_battery_cache
            .iter()
            .map(|(mac, c)| {
                let info = BatteryInfo::from_percent(c.level, false);
                let case = Reading { info, ts: c.ts };
                (mac.clone(), [Reading::default(), Reading::default(), case])
            })
            .collect();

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
            connected_at: 0.0,
            warned_low_bat: false,
            warned_low_case: false,
            last_battery,
            keys: keys::load(),
            low_energy: true,
            can_enable_low_energy: false,
            returning: Returning::default(),
            left: HashMap::new(),
            slept_with: None,
            sleep_until: 0.0,
            attention: Attention::default(),
            apple: false,
            can_change_settings: false,
            sent_away: false,
            last_genuine: None,
            playing: false,
            sounded: Default::default(),
            interrupted: None,
            last_a2dp: HashMap::new(),
            last_mic: None,
            pending_mic: None,
            pending_codec: None,
            popup_quiet_until: 0.0,
            popup_due_until: 0.0,
            seen_disconnected: false,
        }));

        let svc = Arc::new_cyclic(|weak: &Weak<Self>| Self {
            shared,
            aap: Mutex::new(L2capAapClient::new(
                Arc::new(|_| {}),
                Arc::new(|_, _| {}),
                PacketLog::default(),
            )),
            packet_log: PacketLog::default(),
            eq: Equalizer::new(config::runtime_dir().join("eq.conf")),
            spatial: Spatial::new(config::private_dir("spatial"), {
                let weak = weak.clone();
                move |on| {
                    if let Some(s) = weak.upgrade() {
                        s.aap.lock().unwrap().follow_for_sound(on);
                    }
                }
            }),
            mic_test_running: AtomicBool::new(false),
            audio_lock: Arc::default(),
            mic_choice: AtomicU64::new(0),
            connecting: AtomicBool::new(false),
            scanner_stale: AtomicBool::new(false),
            look_closely: tokio::sync::Notify::new(),
            att_lock: Default::default(),
            playing_changed: tokio::sync::Notify::new(),
            turn_changed,
            turns: Mutex::new(Some(turns)),
            events,
            panel: watch::Sender::new(String::new()),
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
                BluezSignal::DeviceStateChanged | BluezSignal::AdapterChanged => {
                    if matches!(sig, BluezSignal::AdapterChanged) {
                        svc_inner.scanner_stale.store(true, Ordering::Relaxed);
                    }
                    let me = svc_inner.clone();
                    svc_inner.rt_handle.spawn(async move {
                        me.refresh().await;
                    });
                }
                BluezSignal::BleProximity(ev) => {
                    svc_inner.on_ble_proximity(ev);
                }
                // It comes before the change of state or after it.
                BluezSignal::Left(mac, why) => {
                    let mut s = svc_inner.shared.lock().unwrap();
                    if s.devices.iter().any(|d| d.mac == mac) {
                        s.on_left(&mac, Some(why));
                        s.left.insert(mac, why);
                    }
                }
            })
            .await;
        });

        let svc_sleep = svc.clone();
        rt_handle.spawn(async move {
            let _ = bluez::watch_sleep(|asleep| {
                svc_sleep.shared.lock().unwrap().on_sleep(asleep);
                if !asleep {
                    svc_sleep.scanner_stale.store(true, Ordering::Relaxed);
                }
            })
            .await;
        });

        rt_handle.spawn(panels::serve(Arc::downgrade(&svc)));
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
                let players = svc_hb.shared.lock().unwrap().take_interrupted(now_ts());
                if !players.is_empty() {
                    mpris::resume_players(&players).await;
                }
                waiting = if svc_hb.awaits_audio() { waiting.saturating_add(1) } else { 0 };
                if ticks.is_multiple_of(4) || (1..15).contains(&waiting) {
                    svc_hb.refresh_audio_only().await;
                }
            }
        });

        // Look for the case being opened while the headphones aren't connected.
        let svc_scan = svc.clone();
        rt_handle.spawn(async move {
            let svc_found = svc_scan.clone();
            let mut scanner = Scanner::new(move |ev| svc_found.on_ble_proximity(ev));
            let mut interval = tokio::time::interval(Duration::from_secs(1));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            while !svc_scan.stop.load(Ordering::Relaxed) {
                tokio::select! {
                    _ = interval.tick() => {}
                    // Sooner if they've just shown up.
                    _ = svc_scan.look_closely.notified() => {}
                }
                if svc_scan.scanner_stale.swap(false, Ordering::Relaxed) {
                    scanner.reset().await;
                }
                scanner.set(svc_scan.how_to_listen(scanner.listens_alone())).await;
            }
            scanner.set(Listen::Off).await;
        });

        // Tell the headphones' other devices what plays here.
        let svc_play = svc.clone();
        rt_handle.spawn(async move {
            let mut playing = false;
            while !svc_play.stop.load(Ordering::Relaxed) {
                svc_play.playing_changed.notified().await;
                playing = svc_play.share_activity(playing).await;
            }
        });
        let svc_play = svc.clone();
        rt_handle.spawn(async move {
            while !svc_play.stop.load(Ordering::Relaxed) {
                let _ = mpris::watch_players(|| svc_play.playing_changed.notify_one()).await;
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        });

        let svc_out = svc.clone();
        std::thread::spawn(move || svc_out.mind_output());

        // Unix IPC socket listener for `podstudio-cli` and Waybar
        let svc_ipc = svc.clone();
        rt_handle.spawn(async move {
            svc_ipc.serve_ipc().await;
        });

        svc
    }

    /// Tells the headphones what this computer does, or goes and gets them if something just
    /// started playing. Returns whether something plays.
    async fn share_activity(self: &Arc<Self>, before: bool) -> bool {
        let players = mpris::get_playing_players().await;
        let playing = !players.is_empty();
        let (activity, bring) = {
            let mut s = self.shared.lock().unwrap();
            s.on_players(&players, now_ts());
            let activity = if s.aap_state.mic_in_use {
                Activity::CALL
            } else if playing && s.audio.is_default_sink {
                Activity::MEDIA
            } else {
                Activity::IDLE
            };
            let bring = (playing && !before).then(|| s.wanted_here()).flatten();
            (activity, bring)
        };
        self.aap.lock().unwrap().set_activity(activity);
        let _ = self.turn_changed.send(());
        if let Some(mac) = bring {
            self.execute(DaemonCommand::Connect { mac: Some(mac) }).await;
        }
        playing
    }

    /// Keeps what sounds here off the headphones while another device plays on them.
    fn mind_output(&self) {
        let Some(turns) = self.turns.lock().unwrap().take() else { return };
        let mut away: Option<Away> = None;
        // The sound wasn't going to them, or the user took it elsewhere.
        let mut elsewhere = false;
        let mut claimed = false;
        let mut busy_at = 0.0;
        loop {
            // With nothing to look after, only when something changes.
            let _ = match away {
                Some(_) => turns.recv_timeout(Duration::from_secs(1)).ok(),
                None => turns.recv().ok(),
            };
            while turns.try_recv().is_ok() {}
            if self.stop.load(Ordering::Relaxed) {
                return;
            }
            let (busy, playing, recording, sink) = {
                let s = self.shared.lock().unwrap();
                let st = &s.aap_state;
                (st.sharing.busy, s.playing, st.mic_in_use, s.audio.sink_name.clone())
            };
            let now = now_ts();
            if busy {
                busy_at = now;
            }
            if !away::is_needed(busy, playing || claimed, away.is_some(), now - busy_at) {
                (away, elsewhere, claimed) = (None, false, false);
                continue;
            }
            match &mut away {
                None if elsewhere || sink.is_empty() => {}
                None => {
                    away = Away::start(&sink);
                    elsewhere = away.is_none();
                }
                Some(a) if a.sink() != sink || !a.is_used() => (away, elsewhere) = (None, true),
                Some(a) => {
                    // Something without media controls, like a game: it's this computer's turn.
                    if a.has_new_sound() && !recording {
                        claimed = true;
                        self.aap.lock().unwrap().set_activity(Activity::MEDIA);
                    }
                }
            }
        }
    }

    /// Creates the AAP client, reporting to this service.
    fn attach_client(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        let on_change = Arc::new(move |st: AAPState| {
            if let Some(s) = weak.upgrade() {
                s.on_aap_state(st);
            }
        });
        let weak = Arc::downgrade(self);
        let on_keys = Arc::new(move |mac: &str, keys: ProximityKeys| {
            if let Some(s) = weak.upgrade() {
                s.on_keys(mac, keys);
            }
        });
        *self.aap.lock().unwrap() =
            L2capAapClient::new(on_change, on_keys, self.packet_log.clone())
                .with_head(self.spatial.head.clone());
    }

    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.turn_changed.send(());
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
                    if let Some(last) = known.and_then(|k| k[i].as_cached()) {
                        *bat = last;
                    }
                }
            }
        }

        StateSnapshot {
            timestamp: now_ts(),
            platform: "linux".into(),
            driver_status: DriverStatus::NativeLinuxL2cap,
            features: PlatformFeatures {
                nearby: s.low_energy,
                can_enable_nearby: s.can_enable_low_energy,
                sharing: (s.apple || s.can_change_settings).then_some(s.apple),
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
        self.publish_panel(&snap);
        let dir = config::runtime_dir();
        if fs::create_dir_all(&dir).is_ok() {
            let mut state = json!(snap);
            hide_heart(&mut state);
            suit_old_command(&mut state);
            if let Ok(json_str) = serde_json::to_string(&state) {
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

    fn publish_panel(&self, snap: &StateSnapshot) {
        let panel = json!(Panel::new(snap, Lang::system())).to_string();
        self.panel.send_if_modified(|now| {
            let changed = *now != panel;
            if changed {
                *now = panel;
            }
            changed
        });
    }

    /// What desktop panels show, and every change to it.
    pub fn watch_panel(&self) -> watch::Receiver<String> {
        if self.panel.borrow().is_empty() {
            self.publish_panel(&self.snapshot());
        }
        self.panel.subscribe()
    }

    /// Opens or hides the window.
    pub fn toggle_window(&self) {
        let _ = self.events.send(PodStudioEvent::TogglePopover);
    }

    pub(crate) fn set_panel_in_use(&self, in_use: bool) {
        let _ = self.events.send(PodStudioEvent::PanelInUse(in_use));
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

    fn how_to_listen(&self, alone: bool) -> Listen {
        let s = self.shared.lock().unwrap();
        let wanted = s.low_energy
            && (s.cfg.ble_open_lid_popup || s.cfg.connect_on_wear)
            && !self.connecting.load(Ordering::Relaxed)
            && !s.devices.is_empty()
            && !s.devices.iter().any(|d| d.connected);
        if wanted {
            s.attention.listen(alone, now_ts())
        } else {
            Listen::Off
        }
    }

    fn on_keys(&self, mac: &str, new: ProximityKeys) {
        let mut s = self.shared.lock().unwrap();
        if s.keys.get(mac) != Some(&new) {
            s.keys.insert(mac.to_string(), new);
            keys::save(&s.keys);
        }
    }

    /// Handles a nearby broadcast. Only this user's own headphones count: everyone's
    /// broadcast the same way.
    fn on_ble_proximity(self: &Arc<Self>, mut ev: BleProximityEvent) {
        let (popup, changed, connect, low_case) = {
            let mut s = self.shared.lock().unwrap();
            let Some((dev, proven)) = s.broadcast_owner(&ev) else { return };
            let exact = s.keys.get(&dev.mac).map_or([false; 3], |k| ev.unlock(k));

            let mut changed = false;
            let mut connect = false;
            let mut low_case = None;
            // While connected, the headphones report exact levels themselves.
            if !dev.connected {
                // Someone else's of the same model, across the room, aren't worth it.
                if (proven || ev.rssi >= WEAR_MIN_RSSI) && s.attention.heard(&ev, now_ts()) {
                    self.look_closely.notify_one();
                }
                changed = s.take_battery(&dev.mac, [&ev.left, &ev.right, &ev.case_bat], exact);
                // Broadcasts aren't signed: someone nearby could repeat a recorded one with other
                // ear flags. At most it connects the user's own headphones, when they're near
                // and idle, so a known address and a block that opens are enough.
                let genuine = proven && (exact[0] || exact[1]);
                connect = genuine && s.should_connect(&dev.mac, &ev);
                if genuine {
                    let address = dev.mac.clone();
                    s.last_genuine = Some(BleProximityEvent { address, ..ev.clone() });
                }
                // Show the best there is of each part, not only what this broadcast says.
                let known = &s.last_battery[&dev.mac];
                for (reading, shown) in
                    known.iter().zip([&mut ev.left, &mut ev.right, &mut ev.case_bat])
                {
                    if shown.available {
                        *shown = reading.info.clone();
                    } else if let Some(last) = reading.as_cached() {
                        *shown = last;
                    }
                }
                low_case = s.low_case(&ev.case_bat);
            }

            // The broadcast address is random: connecting needs the paired one.
            ev.address = dev.mac.clone();
            let opened = s.lid_detector.observe(&ev);
            s.ble_proximity = Some(ev.clone());
            (
                opened && s.cfg.ble_open_lid_popup && !dev.connected,
                changed,
                connect,
                low_case.map(|level| (dev, level)),
            )
        };

        if let Some((dev, level)) = low_case {
            notify_low_case(&self.rt_handle, &dev, level);
        }
        if connect {
            let (me, mac) = (self.clone(), ev.address.clone());
            self.rt_handle.spawn(async move {
                // They may be connecting by themselves too: whoever gets there first.
                me.execute(DaemonCommand::Connect { mac: Some(mac) }).await;
            });
        }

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
        let lost;

        {
            let mut s = self.shared.lock().unwrap();
            let active_dev = Self::pick_device(&s.devices, &s.active_mac).cloned();

            if let Some(dev) = &active_dev {
                s.take_battery(&dev.mac, [&st.left, &st.right, &st.case], [true; 3]);
                if let Some(level) = s.low_case(&st.case) {
                    notify_low_case(&self.rt_handle, dev, level);
                }
            }

            // Another device started playing on them: it's its turn. Like between Apple devices,
            // this one waits for the user to press play again.
            lost = st.sharing.lost > s.aap_state.sharing.lost;
            if lost {
                s.paused_players.clear();
                s.mic_paused.clear();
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

            if st.sharing != s.aap_state.sharing {
                let _ = self.turn_changed.send(());
            }
            s.aap_state = st;
        }
        if let Some((dev, now)) = popup {
            // The snapshot knows the last level of whatever isn't reporting now.
            let ev = opened_case(&dev, &self.snapshot().aap, now);
            let _ = self.events.send(PodStudioEvent::OpenLidPopup(ev));
        }

        if lost {
            self.rt_handle.spawn(async {
                mpris::pause_players(&mpris::get_playing_players().await).await;
            });
        }
        if mic_started || mic_ended {
            self.playing_changed.notify_one();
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
        let low_energy = bluez::has_low_energy().await;
        let apple = bluez::looks_apple().await;
        let dev_opt = {
            let mut s = self.shared.lock().unwrap();
            s.low_energy = low_energy;
            s.apple = apple;
            s.can_change_settings = bluez::can_change_settings();
            s.can_enable_low_energy = !low_energy && bluez::can_enable_low_energy();
            s.devices = devs;
            Self::pick_device(&s.devices, &s.active_mac).cloned()
        };

        let active = dev_opt.as_ref().map(|d| d.mac.clone());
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
                    s.sent_away = false;
                    s.returning.arrived(&dev.mac);
                    s.left.remove(&dev.mac);
                    if newly {
                        s.warned_low_bat = false;
                        let now = now_ts();
                        s.connected_at = now;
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

                self.open_link(&dev, &au);
                self.sync_filters().await;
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
        let dev_mac = self.aap.lock().unwrap().mac().map(str::to_string).or(active);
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
            if s.prev_connected {
                if let Some(mac) = dev_mac {
                    let why = s.left.remove(&mac);
                    if why == Some(Left::Lost) {
                        s.on_lost_sound(now_ts());
                    }
                    s.on_left(&mac, why);
                }
            }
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
        self.sync_filters().await;
        self.publish_state();
    }

    /// Connected, but the system hasn't created the audio output yet.
    fn awaits_audio(&self) -> bool {
        let s = self.shared.lock().unwrap();
        s.audio.sink_name.is_empty()
            && Self::pick_device(&s.devices, &s.active_mac).is_some_and(|d| d.connected)
    }

    /// Starts talking to the headphones, unless it's too soon.
    fn open_link(&self, dev: &BTDevice, audio: &AudioStatus) {
        // Locked before looking: whoever disconnects says so first and stops the link after.
        let mut aap = self.aap.lock().unwrap();
        {
            let s = self.shared.lock().unwrap();
            // Opening it with headphones that just left would bring them back.
            let here = s.prev_connected
                && Self::pick_device(&s.devices, &s.active_mac)
                    .is_some_and(|d| d.connected && d.mac == dev.mac);
            if !here || (s.apple && waits_for_sound(audio, now_ts() - s.connected_at)) {
                return;
            }
        }
        if aap.mac() != Some(dev.mac.as_str()) {
            let stereo_mic = dev.has_stereo_mic().then(|| dev.display_name());
            aap.start(&dev.mac, dev.capabilities.requires_off_mode_unlock, stereo_mic);
        }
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
            s.set_audio(au.clone());
            s.audio != before
        };
        self.open_link(&dev, &au);
        if changed {
            self.playing_changed.notify_one();
            self.sync_filters().await;
            self.publish_state();
        }
    }

    /// The headphones' output, while they play in stereo.
    fn stereo_output(&self) -> Option<String> {
        let s = self.shared.lock().unwrap();
        (!s.audio.in_mic_profile()).then(|| s.audio.sink_name.clone())
    }

    /// Runs the equalizer on it.
    async fn sync_eq(&self) -> bool {
        let sink = self.stereo_output();
        let cfg = self.shared.lock().unwrap().cfg.eq.clone();
        tokio::task::block_in_place(|| self.eq.apply(sink.as_deref(), &cfg))
    }

    async fn sync_spatial(&self) -> bool {
        let sink = self.stereo_output();
        let cfg = self.shared.lock().unwrap().cfg.spatial;
        tokio::task::block_in_place(|| self.spatial.apply(sink.as_deref(), cfg))
    }

    async fn sync_filters(&self) {
        self.sync_eq().await;
        self.sync_spatial().await;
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

    /// The headphones to talk to about the settings that AAP doesn't carry.
    fn for_own_settings(&self, dev: Option<BTDevice>) -> Result<BTDevice, Failure> {
        let dev = dev.filter(|d| d.connected).ok_or(Failure::NoDevice)?;
        let s = self.shared.lock().unwrap();
        let ready = s.apple && !lacks_output(&s.audio) && !lacks_stereo(&s.audio);
        ready.then_some(dev).ok_or(Failure::NotReady)
    }

    async fn transparency(&self, dev: Option<BTDevice>, new: Option<Transparency>) -> Value {
        let dev = match self.for_own_settings(dev) {
            Ok(dev) => dev,
            Err(failure) => return self.reply(Err(failure)),
        };
        // One at a time: there's a single channel for this.
        let _turn = self.att_lock.lock().await;
        match att::transparency(&dev.mac, new).await {
            Ok(now) => {
                let mut out = self.reply(Ok(()));
                out["transparency"] = json!(now);
                out
            }
            Err(failure) => self.reply(Err(failure)),
        }
    }

    async fn loud_sounds(&self, dev: Option<BTDevice>, new: Option<bool>) -> Value {
        let dev = match self.for_own_settings(dev) {
            Ok(dev) => dev,
            Err(failure) => return self.reply(Err(failure)),
        };
        let _turn = self.att_lock.lock().await;
        match att::loud_sounds(&dev.mac, new).await {
            Ok(now) => {
                let mut out = self.reply(Ok(()));
                out["loud_sounds"] = json!(now);
                out
            }
            Err(failure) => self.reply(Err(failure)),
        }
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

    /// Makes other headphones the active ones.
    fn switch_to(&self, mac: &str) {
        if self.shared.lock().unwrap().active_mac.eq_ignore_ascii_case(mac) {
            return;
        }
        // Before anything else: what the old ones still report is theirs. Kept locked, so that
        // nobody starts them again meanwhile.
        let mut aap = self.aap.lock().unwrap();
        aap.stop();
        let mut s = self.shared.lock().unwrap();
        s.active_mac = mac.to_string();
        s.cfg.preferred_mac = mac.to_string();
        s.prev_in_ear_count = None;
        s.prev_connected = false;
        s.paused_players.clear();
        s.mic_paused.clear();
        s.aap_state = AAPState::default();
        config::save_config(&s.cfg);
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
                self.switch_to(&mac.to_ascii_uppercase());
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
                // The pop-up may connect headphones other than the selected ones.
                self.switch_to(&target);
                let _ = tokio::task::spawn_blocking(move || {
                    audio::set_default_sink(&audio::get_audio_status(&target).sink_name)
                })
                .await;
                self.refresh().await;
                self.reply(Ok(()))
            }
            DaemonCommand::Disconnect { mac } => {
                self.shared.lock().unwrap().sent_away = true;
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
                let mask = dev_opt
                    .as_ref()
                    .and_then(|d| self.shared.lock().unwrap().cfg.press_modes.get(&d.mac).copied())
                    .unwrap_or(podstudio_core::state::USUAL_PRESS_MODES);
                let next = aap().cycle_listening_mode(mask);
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
            DaemonCommand::SetPressModes { mask } => {
                let mask = mask & 0x0F;
                if mask.count_ones() < 2 {
                    return self.reply(Err(Failure::InvalidValue));
                }
                let Some(dev) = dev_opt else {
                    return self.reply(Err(Failure::NoDevice));
                };
                if !aap().set_press_modes(mask) {
                    return self.sent(false);
                }
                self.update_config(|cfg| {
                    cfg.press_modes.insert(dev.mac, mask);
                })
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
            DaemonCommand::GetLoudSounds => self.loud_sounds(dev_opt, None).await,
            DaemonCommand::SetLoudSounds { enabled } => {
                self.loud_sounds(dev_opt, Some(enabled)).await
            }
            DaemonCommand::SetMicMode { mode } => {
                let ok = aap().set_mic_mode(mode);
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
            DaemonCommand::SetHeartRate { enabled } => {
                let ok = aap().set_heart_rate(enabled);
                self.sent(ok)
            }
            DaemonCommand::SetSharing { enabled } => {
                if !bluez::can_change_settings() {
                    return self.reply(Err(Failure::Unsupported));
                }
                let result = tokio::task::spawn_blocking(move || bluez::set_apple(enabled))
                    .await
                    .unwrap_or(Err(Failure::SharingFailed));
                if result.is_ok() {
                    // Bluetooth is restarting.
                    for _ in 0..20 {
                        tokio::time::sleep(Duration::from_millis(500)).await;
                        if bluez::looks_apple().await == enabled
                            && !bluez::list_paired_devices().await.is_empty()
                        {
                            break;
                        }
                    }
                }
                self.scanner_stale.store(true, Ordering::Relaxed);
                self.refresh().await;
                self.reply(result)
            }
            DaemonCommand::PairAgain => {
                let Some(dev) = dev_opt else {
                    return self.reply(Err(Failure::NoDevice));
                };
                self.shared.lock().unwrap().popup_quiet_until = now_ts() + 120.0;
                self.connecting.store(true, Ordering::Relaxed);
                let result = bluez::pair_again(&dev.mac, &dev.product_id).await;
                self.connecting.store(false, Ordering::Relaxed);
                self.refresh().await;
                self.reply(result)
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
            DaemonCommand::GetTransparency => self.transparency(dev_opt, None).await,
            DaemonCommand::SetTransparency { config } => {
                self.transparency(dev_opt, Some(config)).await
            }
            DaemonCommand::SetEq { config: eq } => {
                if eq.enabled && !eq::is_available() {
                    return self.reply(Err(Failure::Unsupported));
                }
                self.update_config(|cfg| cfg.eq = eq);
                let ok = self.sync_eq().await;
                self.reply(ok.then_some(()).ok_or(Failure::EqFailed))
            }
            DaemonCommand::SetSpatial { enabled, follow } => {
                if enabled == Some(true) && !eq::is_available() {
                    return self.reply(Err(Failure::Unsupported));
                }
                self.update_config(|cfg| {
                    cfg.spatial.enabled = enabled.unwrap_or(cfg.spatial.enabled);
                    cfg.spatial.follow = follow.unwrap_or(cfg.spatial.follow);
                });
                let ok = self.sync_spatial().await;
                self.reply(ok.then_some(()).ok_or(Failure::SpatialFailed))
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
            DaemonCommand::SetConnectOnWear { enabled } => {
                self.update_config(|cfg| cfg.connect_on_wear = enabled)
            }
            DaemonCommand::EnableLowEnergy => {
                if !bluez::can_enable_low_energy() {
                    return self.reply(Err(Failure::Unsupported));
                }
                let result = tokio::task::spawn_blocking(bluez::enable_low_energy)
                    .await
                    .unwrap_or(Err(Failure::LowEnergyFailed));
                if result.is_ok() {
                    self.shared.lock().unwrap().popup_quiet_until = now_ts() + 30.0;
                    self.connecting.store(true, Ordering::Relaxed);
                    // Restarting Bluetooth dropped them: put things back as they were.
                    let back = dev_opt.filter(|d| d.connected).map(|d| d.mac);
                    for _ in 0..20 {
                        tokio::time::sleep(Duration::from_millis(500)).await;
                        let ready = match &back {
                            Some(mac) => bluez::connect_device(mac).await.is_ok(),
                            None => !bluez::list_paired_devices().await.is_empty(),
                        };
                        if ready {
                            break;
                        }
                    }
                    self.connecting.store(false, Ordering::Relaxed);
                }
                self.refresh().await;
                self.reply(result)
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

    /// Answers a line another program sent.
    async fn answer(self: &Arc<Self>, line: &str) -> Value {
        let mut out = if line.contains("\"toggle_popover\"") {
            let _ = self.events.send(PodStudioEvent::TogglePopover);
            json!({ "ok": true })
        } else if line.contains("\"show_popup\"") {
            self.reply(self.show_popup())
        } else {
            match serde_json::from_str::<DaemonCommand>(line) {
                // Only whoever is looking at the app measures.
                Ok(DaemonCommand::SetHeartRate { .. }) => self.reply(Err(Failure::Unsupported)),
                Ok(cmd) => self.execute(cmd).await,
                Err(e) => json!({ "ok": false, "error": e.to_string() }),
            }
        };
        if let Some(state) = out.get_mut("state") {
            hide_heart(state);
        }
        out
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
                        if line.contains("\"watch\"") {
                            let mut panel = me.watch_panel();
                            loop {
                                let now = panel.borrow_and_update().clone();
                                if w.write_all(format!("{now}\n").as_bytes()).await.is_err() {
                                    return;
                                }
                                tokio::select! {
                                    changed = panel.changed() => if changed.is_err() { return },
                                    // Nothing else is expected: it closed.
                                    _ = reader.read_line(&mut line) => return,
                                }
                            }
                        }
                        let resp = me.answer(line.trim()).await;
                        let _ = w.write_all(format!("{resp}\n").as_bytes()).await;
                    });
                }
                _ => continue,
            }
        }
        let _ = fs::remove_file(&sock_path);
    }
}

/// The heart rate stays in the app: other programs get the state without it.
fn hide_heart(state: &mut Value) {
    state["aap"]["heart"] = json!(podstudio_core::heart::HeartRate::default());
}

/// The `podstudio` command up to 2.3 can't read a state without this, and it's often updated
/// apart from the app.
fn suit_old_command(state: &mut Value) {
    state["aap"]["custom_transparency"] = json!({
        "enabled": false, "amplification": 0.0, "balance": 0.0, "tone": 0.0,
        "ambient_noise_reduction": 0.0, "conversation_boost": false,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use podstudio_core::state::{EAR_IN_EAR, EAR_OUT_OF_EAR};
    use podstudio_core::{CodecOption, FormFactor, MODE_ANC, MODE_TRANSPARENCY};
    use std::os::fd::{AsRawFd, OwnedFd};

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
        {
            let mut s = svc.shared.lock().unwrap();
            s.devices = vec![device(MAC, connected)];
            // Tests share the directory: don't pick up what another one saved.
            s.keys.clear();
        }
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
            timestamp: 100.0,
            ..Default::default()
        }
    }

    #[test]
    fn joins_shared_headphones_only_with_room() {
        let (_rt, svc) = service(false);
        let mut s = svc.shared.lock().unwrap();
        s.cfg.connect_on_wear = true;
        let joins = |s: &mut SharedState, hosts: u8, in_call: bool| {
            s.returning = Returning::default();
            let ev = BleProximityEvent { left_in_ear: true, in_use: hosts > 0, hosts, in_call, rssi: -60, ..Default::default() };
            s.should_connect(MAC, &ev)
        };
        assert!(joins(&mut s, 0, false));
        assert!(!joins(&mut s, 1, false), "it would take them from the phone");
        s.apple = true;
        assert!(joins(&mut s, 1, false));
        assert!(!joins(&mut s, 1, true), "in a call");
        assert!(!joins(&mut s, 2, false), "it would push one out");
        s.playing = true;
        assert!(!joins(&mut s, 1, false), "the phone would go quiet");
        s.playing = false;
        s.sent_away = true;
        assert!(!joins(&mut s, 1, false), "the user disconnected them");
    }

    #[test]
    fn waits_for_sound_only_right_after_connecting() {
        let none = AudioStatus::default();
        let calls = AudioStatus { card_name: "bluez_card.AA".into(), ..Default::default() };
        let mut stereo = calls.clone();
        stereo.codecs.push(CodecOption { profile: "a2dp-sink".into(), label: "AAC".into() });
        assert!(waits_for_sound(&none, 0.5) && waits_for_sound(&calls, 9.0));
        assert!(!waits_for_sound(&none, 11.0), "they may never get it");
        assert!(!waits_for_sound(&stereo, 0.0));
        assert!(!waits_for_sound(&none, -5.0), "the clock went back");
    }

    #[test]
    fn playing_brings_them_only_if_worn_and_shared() {
        let (_rt, svc) = service(false);
        let mut s = svc.shared.lock().unwrap();
        let near = |hosts, ts| BleProximityEvent { address: MAC.into(), hosts, timestamp: ts, ..Default::default() };
        // Anyone can send one that only looks like theirs.
        s.ble_proximity = Some(near(1, now_ts()));
        s.returning.heard(MAC, true, now_ts());
        s.apple = true;
        assert_eq!(s.wanted_here(), None);
        s.apple = false;
        s.last_genuine = Some(near(1, now_ts()));
        assert_eq!(s.wanted_here(), None, "not shared");
        s.apple = true;
        assert_eq!(s.wanted_here().as_deref(), Some(MAC));
        s.last_genuine = Some(near(2, now_ts()));
        assert_eq!(s.wanted_here(), None);
        s.last_genuine = Some(near(1, now_ts() - 3600.0));
        assert_eq!(s.wanted_here(), None, "heard long ago");
        s.last_genuine = Some(near(1, now_ts()));
        s.returning.heard(MAC, false, now_ts());
        assert_eq!(s.wanted_here(), None, "not worn");
    }

    #[test]
    fn other_programs_never_get_the_heart_rate() {
        let (rt, svc) = service(true);
        svc.shared.lock().unwrap().aap_state.heart.bpm = Some(72);
        assert_eq!(svc.snapshot().aap.heart.bpm, Some(72));
        for cmd in [r#"{"action":"get_state"}"#, r#"{"action":"show_popup"}"#] {
            let out = rt.block_on(svc.answer(cmd));
            assert_eq!(out["ok"], true, "{out}");
            assert!(out["state"]["aap"]["heart"]["bpm"].is_null());
        }
        let out = rt.block_on(svc.answer(r#"{"action":"set_heart_rate","enabled":true}"#));
        assert_eq!(out["ok"], false);
        let mut disk = json!(svc.snapshot());
        hide_heart(&mut disk);
        let disk: StateSnapshot = serde_json::from_value(disk).unwrap();
        assert_eq!(disk.aap.heart, Default::default());
        // A command and an app of different versions understand each other.
        let mut older = json!(svc.snapshot());
        for (part, new) in [("aap", "heart"), ("aap", "sharing"), ("features", "sharing")] {
            older[part].as_object_mut().unwrap().remove(new).unwrap();
        }
        assert!(serde_json::from_value::<StateSnapshot>(older).is_ok());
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
    fn switching_headphones_keeps_each_ones_battery() {
        const OTHER: &str = "AA:BB:CC:00:00:02";
        let (_rt, svc) = service(true);
        svc.shared.lock().unwrap().devices.push(device(OTHER, false));
        svc.shared.lock().unwrap().active_mac = MAC.into();
        let peer = link(&svc);
        // Left 94, right 95, case 66.
        let pkt = [
            4u8, 0, 4, 0, 4, 0, 3, 4, 1, 94, 2, 1, 2, 1, 95, 2, 1, 8, 1, 66, 2, 1,
        ];
        let sent = unsafe { libc::send(peer.as_raw_fd(), pkt.as_ptr().cast(), pkt.len(), 0) };
        assert_eq!(sent, pkt.len() as isize);
        let s = svc.clone();
        within_5s(move || {
            while s.snapshot().aap.case.level != Some(66) {
                std::thread::sleep(Duration::from_millis(5));
            }
        });

        let s = svc.clone();
        within_5s(move || s.switch_to(OTHER));
        let aap = svc.snapshot().aap;
        assert_eq!([aap.left, aap.right, aap.case].map(|b| b.level), [None; 3]);
        assert!(!svc.shared.lock().unwrap().cfg.case_battery_cache.contains_key(OTHER));

        let s = svc.clone();
        within_5s(move || s.switch_to(MAC));
        let aap = svc.snapshot().aap;
        assert_eq!(
            [aap.left, aap.right, aap.case].map(|b| (b.level, b.cached)),
            [(Some(94), true), (Some(95), true), (Some(66), true)]
        );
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
        let (none, case) = (BatteryInfo::default(), BatteryInfo::from_percent(40, false));
        svc.shared.lock().unwrap().take_battery(MAC, [&none, &none, &case], [true; 3]);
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

    /// A broadcast from the headphones whose keys we have, or from someone else's.
    fn sealed_broadcast(mine: bool, case: u8) -> BleProximityEvent {
        use podstudio_core::proximity::testing;
        BleProximityEvent {
            address: if mine { testing::ADDRESS } else { "5A:11:22:33:44:55" }.into(),
            sealed: Some(testing::seal(87, 64, case)),
            main_is_left: true,
            ..broadcast("AirPods Pro 3", case / 10)
        }
    }

    fn with_keys(svc: &LinuxPodStudioService) {
        // Not through `on_keys`: tests run at once and would all write the same file.
        svc.shared.lock().unwrap().keys.insert(MAC.into(), podstudio_core::proximity::testing::keys());
    }

    #[test]
    fn keys_give_exact_levels_and_rule_out_strangers() {
        let (_rt, svc) = service(false);
        with_keys(&svc);
        svc.on_ble_proximity(sealed_broadcast(false, 35));
        assert_eq!(svc.snapshot().aap.case.level, None, "same model, someone else's");

        svc.on_ble_proximity(sealed_broadcast(true, 74));
        let aap = svc.snapshot().aap;
        let levels = [aap.left, aap.right, aap.case].map(|b| b.level);
        assert_eq!(levels, [Some(87), Some(64), Some(74)]);
    }

    /// The case at 11%, charged since, opened again: the old level must not stay.
    #[test]
    fn an_old_case_level_is_replaced_and_dated() {
        let (_rt, svc) = service(false);
        svc.shared.lock().unwrap().last_battery.insert(
            MAC.into(),
            [Reading::default(), Reading::default(), Reading {
                info: BatteryInfo::from_percent(11, false),
                ts: 1000.0,
            }],
        );
        let case = svc.snapshot().aap.case;
        assert_eq!((case.level, case.cached, case.seen_ts), (Some(11), true, Some(1000.0)));

        // Rough, but it agrees: the exact level stays, seen just now.
        svc.on_ble_proximity(broadcast("AirPods Pro 3", 1));
        let case = svc.snapshot().aap.case;
        assert_eq!(case.level, Some(11));
        assert!(case.seen_ts.unwrap() > 1000.0);

        svc.on_ble_proximity(broadcast("AirPods Pro 3", 9));
        assert_eq!(svc.snapshot().aap.case.level, Some(90));
    }

    /// What a broadcast from the ears leads to.
    fn worn(s: &mut SharedState, rssi: i16, hosts: u8, plays: bool) -> bool {
        let ev = BleProximityEvent {
            left_in_ear: true, in_use: hosts > 0, hosts, plays, rssi, ..Default::default()
        };
        s.should_connect(MAC, &ev)
    }

    #[test]
    fn connects_when_put_on_with_nothing_else_using_them() {
        let (_rt, svc) = service(false);
        let mut s = svc.shared.lock().unwrap();
        s.on_left(MAC, Some(Left::Gone));
        assert!(!worn(&mut s, -60, 0, false), "another device took them");
        assert!(!s.should_connect(MAC, &BleProximityEvent { rssi: -60, ..Default::default() }));
        assert!(!worn(&mut s, -60, 1, false), "a phone has them");
        s.cfg.connect_on_wear = false;
        assert!(!worn(&mut s, -60, 0, false));
        s.cfg.connect_on_wear = true;
        assert!(worn(&mut s, -60, 0, false));
        assert!(!worn(&mut s, -60, 0, false), "already trying");
    }

    #[test]
    fn walking_back_in_with_them_on_connects_once_near() {
        let (_rt, svc) = service(false);
        let mut s = svc.shared.lock().unwrap();
        s.on_left(MAC, Some(Left::Lost));
        assert!(!worn(&mut s, -92, 0, false), "at the door");
        assert!(worn(&mut s, -70, 0, false), "at the desk");
    }

    #[test]
    fn walking_back_in_leaves_the_phone_its_music() {
        let (_rt, svc) = service(false);
        let mut s = svc.shared.lock().unwrap();
        s.apple = true;
        s.on_left(MAC, Some(Left::Lost));
        assert!(!worn(&mut s, -60, 1, true));
        assert!(worn(&mut s, -60, 1, false), "the music stopped");
    }

    /// Music on them, until they go out of reach and the system pauses it.
    fn walked_away(s: &mut SharedState, at: f64) {
        s.audio.is_default_sink = true;
        s.on_players(&["spotify".into()], at - 60.0);
        s.on_lost_sound(at);
        s.audio = AudioStatus::default();
        s.on_players(&[], at + 0.5);
    }

    fn back_on(s: &mut SharedState) {
        s.audio.is_default_sink = true;
        s.aap_state.ear_data_received = true;
        s.aap_state.primary_ear = podstudio_core::state::EAR_IN_EAR;
    }

    #[test]
    fn music_cut_by_walking_away_goes_on_when_back() {
        let (_rt, svc) = service(false);
        let mut s = svc.shared.lock().unwrap();
        walked_away(&mut s, 1000.0);
        assert!(s.take_interrupted(1001.0).is_empty(), "not on the speakers");
        back_on(&mut s);
        assert_eq!(s.take_interrupted(1120.0), ["spotify"]);
        assert!(s.take_interrupted(1121.0).is_empty(), "once");

        walked_away(&mut s, 2000.0);
        back_on(&mut s);
        assert!(s.take_interrupted(2400.0).is_empty(), "too long ago");

        walked_away(&mut s, 3000.0);
        back_on(&mut s);
        s.aap_state.sharing.busy = true;
        assert!(s.take_interrupted(3060.0).is_empty(), "the phone plays on them");
        s.aap_state.sharing.busy = false;
        assert!(s.take_interrupted(3070.0).is_empty(), "and it isn't kept for later");
    }

    #[test]
    fn coming_back_does_not_take_them_from_the_phone() {
        let (_rt, svc) = service(false);
        let mut s = svc.shared.lock().unwrap();
        walked_away(&mut s, 1000.0);
        back_on(&mut s);
        s.aap_state.sharing.elsewhere = true;
        assert!(s.take_interrupted(1030.0).is_empty(), "used with the phone meanwhile");
        s.aap_state.sharing.elsewhere = false;
        assert!(s.take_interrupted(1031.0).is_empty(), "and it isn't kept for later");
    }

    #[test]
    fn nothing_goes_on_at_the_edge_of_their_reach() {
        let (_rt, svc) = service(false);
        let mut s = svc.shared.lock().unwrap();
        s.active_mac = MAC.into();
        let heard = |rssi, timestamp| {
            Some(BleProximityEvent { address: MAC.into(), rssi, timestamp, ..Default::default() })
        };
        walked_away(&mut s, 1000.0);
        back_on(&mut s);
        s.ble_proximity = heard(-84, 1003.0);
        assert!(s.take_interrupted(1004.0).is_empty());
        s.ble_proximity = heard(-60, 1015.0);
        assert_eq!(s.take_interrupted(1016.0), ["spotify"], "closer");

        walked_away(&mut s, 2000.0);
        back_on(&mut s);
        s.ble_proximity = heard(-84, 2003.0);
        assert!(s.take_interrupted(2032.0).is_empty());
        assert_eq!(s.take_interrupted(2034.0), ["spotify"], "it holds");
    }

    #[test]
    fn nothing_starts_that_was_not_cut() {
        let (_rt, svc) = service(false);
        let mut s = svc.shared.lock().unwrap();
        // Paused by the user a while before.
        s.audio.is_default_sink = true;
        s.on_players(&["spotify".into()], 900.0);
        s.on_players(&[], 950.0);
        s.on_lost_sound(1000.0);
        back_on(&mut s);
        assert!(s.take_interrupted(1010.0).is_empty());
        // Moved to the speakers before leaving.
        s.on_players(&["spotify".into()], 1100.0);
        s.audio.is_default_sink = false;
        s.on_players(&["spotify".into()], 1200.0);
        s.on_lost_sound(1300.0);
        s.on_players(&[], 1301.0);
        back_on(&mut s);
        assert!(s.take_interrupted(1310.0).is_empty());
        // It went on through the speakers, and the user paused it there.
        walked_away(&mut s, 2000.0);
        s.on_players(&["spotify".into()], 2010.0);
        s.on_players(&[], 2020.0);
        back_on(&mut s);
        assert!(s.take_interrupted(2030.0).is_empty());
    }

    #[test]
    fn disconnected_by_hand_they_stay_away() {
        for (why, apple) in [(Left::Dismissed, true), (Left::Dismissed, false)] {
            let (_rt, svc) = service(false);
            let mut s = svc.shared.lock().unwrap();
            s.apple = apple;
            s.on_left(MAC, Some(why));
            // The change of state comes later, and says nothing about why.
            s.on_left(MAC, None);
            assert!(!worn(&mut s, -50, 0, false));
            assert!(!worn(&mut s, -50, 1, false));
        }
    }

    #[test]
    fn waking_up_brings_them_back() {
        for order in [[true, false], [false, true]] {
            let (_rt, svc) = service(true);
            let mut s = svc.shared.lock().unwrap();
            s.returning.arrived(MAC);
            s.on_sleep(true);
            for wakes in order {
                if wakes {
                    s.on_sleep(false);
                } else {
                    s.devices[0].connected = false;
                    s.on_left(MAC, Some(Left::Dismissed));
                }
            }
            assert!(!s.sent_away);
            assert!(worn(&mut s, -60, 0, false), "{order:?}");
        }
    }

    #[test]
    fn a_copied_address_is_not_proof() {
        let (_rt, svc) = service(false);
        with_keys(&svc);
        let copied = BleProximityEvent { address: MAC.into(), ..sealed_broadcast(true, 74) };
        let s = svc.shared.lock().unwrap();
        assert!(!s.broadcast_owner(&copied).unwrap().1);
        assert!(s.broadcast_owner(&sealed_broadcast(true, 74)).unwrap().1);
        assert!(s.broadcast_owner(&sealed_broadcast(false, 74)).is_none());
    }

    #[test]
    fn warns_about_a_low_case_once() {
        let (_rt, svc) = service(true);
        let mut s = svc.shared.lock().unwrap();
        s.cfg.notifications = true;
        let at = |level| BatteryInfo::from_percent(level, false);
        assert_eq!(s.low_case(&at(50)), None);
        assert_eq!(s.low_case(&at(20)), Some(20));
        assert_eq!(s.low_case(&at(12)), None);
        assert_eq!(s.low_case(&BatteryInfo::default()), None);
        assert_eq!(s.low_case(&BatteryInfo::from_percent(15, true)), None);
        assert_eq!(s.low_case(&at(15)), Some(15), "again after charging");
    }

    #[test]
    fn keys_are_stored_for_this_user_only() {
        let (_rt, svc) = service(false);
        svc.on_keys(MAC, podstudio_core::proximity::testing::keys());
        let file = config::config_dir().join("keys.json");
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(keys::load().get(MAC), Some(&podstudio_core::proximity::testing::keys()));
        let shown = serde_json::to_string(&svc.snapshot()).unwrap();
        assert!(!shown.contains("5a5a5a5a"));
    }
}
