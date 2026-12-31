//! Unified async orchestrator for PodStudio on Linux.
//!
//! Combines zero-polling BlueZ D-Bus signals, Apple Continuity BLE `0x004C` proximity
//! detection, native L2CAP `PSM 0x1001` AAP transport, PipeWire audio control, MPRIS2
//! auto-pause/resume, Unix socket IPC (for `podstudio-cli` / Waybar), and live broadcast events.

mod commands;
mod events;
mod ipc;
mod mic_test;
mod shared;
#[cfg(test)]
mod tests;

use commands::*;
use events::*;
use ipc::*;
use shared::*;

use crate::att;
use crate::away::{self, Away};
use crate::attention::{Attention, Listen};
use crate::returning::{Left, Returning};
use crate::audio;
use crate::bluez::{self, BluezSignal, Scanner};
use crate::config;
use crate::keys::{self, Keyring};
use crate::l2cap::{L2capAapClient, PacketLog};
use crate::mic;
use crate::mpris;
use crate::panels;
use crate::sound::{self, Sound};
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
    OpenPopover,
    /// A desktop panel shows the headphones, so the tray icon would repeat it.
    PanelInUse(bool),
}

pub struct LinuxPodStudioService {
    shared: Arc<Mutex<SharedState>>,
    /// Never lock this from `on_aap_state`, `snapshot` or anything they call:
    /// the client reports changes while its caller still holds the lock.
    aap: Mutex<L2capAapClient>,
    packet_log: PacketLog,
    sound: Sound,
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
            sound: Sound::new(config::private_dir("sound"), {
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
                .with_head(self.sound.head.clone());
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
                equalizer: sound::is_available(),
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
}
