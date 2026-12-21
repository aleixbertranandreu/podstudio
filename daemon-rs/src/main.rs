mod aap;
mod models;
mod system;

use crate::aap::AAPClient;
use crate::models::{
    listening_mode_name, AAPState, AppConfig, AudioStatus, BTDevice, CachedBattery, StateSnapshot,
    MODE_ANC,
};
use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn now_ts() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

struct SharedState {
    cfg: AppConfig,
    devices: Vec<BTDevice>,
    active_mac: String,
    audio: AudioStatus,
    aap_state: AAPState,
    prev_in_ear_count: Option<u8>,
    paused_players: Vec<String>,
    prev_connected: bool,
    warned_low_bat: bool,
    last_dev_scan: Option<Instant>,
}

struct Daemon {
    shared: Arc<Mutex<SharedState>>,
    aap: Mutex<AAPClient>,
    stop: Arc<AtomicBool>,
}

impl Daemon {
    fn new(stop: Arc<AtomicBool>) -> Arc<Self> {
        let cfg = system::load_config();
        let active_mac = cfg.preferred_mac.clone();
        let shared = Arc::new(Mutex::new(SharedState {
            cfg,
            devices: Vec::new(),
            active_mac,
            audio: AudioStatus::default(),
            aap_state: AAPState::default(),
            prev_in_ear_count: None,
            paused_players: Vec::new(),
            prev_connected: false,
            warned_low_bat: false,
            last_dev_scan: None,
        }));

        // Placeholder client replaced right after Arc construction
        let dummy = Arc::new(|_| {});
        let daemon = Arc::new(Self {
            shared,
            aap: Mutex::new(AAPClient::new(dummy)),
            stop,
        });

        let weak = Arc::downgrade(&daemon);
        let on_change = Arc::new(move |st: AAPState| {
            if let Some(d) = weak.upgrade() {
                d.on_aap_state(st);
            }
        });
        *daemon.aap.lock().unwrap() = AAPClient::new(on_change);
        daemon
    }

    fn on_aap_state(&self, st: AAPState) {
        let mut to_pause = false;
        let mut to_resume: Vec<String> = Vec::new();
        let mut notify_low: Option<(String, u8)> = None;

        {
            let mut s = self.shared.lock().unwrap();
            let active_dev = system::pick_device(&s.devices, &s.active_mac).cloned();

            // Cache last known valid case battery per device MAC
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
                    system::save_config(&s.cfg);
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
            thread::spawn(move || {
                let playing = system::get_playing_players();
                if !playing.is_empty() {
                    system::pause_players(&playing);
                    shared.lock().unwrap().paused_players = playing;
                }
            });
        }
        if !to_resume.is_empty() {
            thread::spawn(move || {
                system::resume_players(&to_resume);
            });
        }
        if let Some((name, min_b)) = notify_low {
            system::notify(&name, &format!("Low battery: {min_b}% remaining"));
        }

        self.write_state();
    }

    fn build_snapshot(&self) -> StateSnapshot {
        let log = self.aap.lock().unwrap().packet_log();
        let s = self.shared.lock().unwrap();
        let dev = system::pick_device(&s.devices, &s.active_mac).cloned();
        StateSnapshot {
            timestamp: now_ts(),
            backend: "rust",
            config: s.cfg.clone(),
            active_mac: dev.as_ref().map(|d| d.mac.clone()).unwrap_or_default(),
            device: dev,
            devices: s.devices.clone(),
            audio: s.audio.clone(),
            aap: s.aap_state.clone(),
            packet_log: log.into_iter().rev().take(30).rev().collect(),
        }
    }

    fn write_state(&self) {
        let dir = system::runtime_dir();
        if fs::create_dir_all(&dir).is_err() {
            return;
        }
        let snap = self.build_snapshot();
        if let Ok(json) = serde_json::to_string(&snap) {
            let target = system::state_file();
            let tmp = target.with_extension("json.tmp");
            if fs::write(&tmp, json).is_ok() {
                let _ = fs::rename(&tmp, &target);
            }
        }
    }

    fn refresh_once(&self, force_scan: bool) {
        let need_scan = {
            let s = self.shared.lock().unwrap();
            force_scan
                || s.devices.is_empty()
                || s.last_dev_scan
                    .is_none_or(|t| t.elapsed() >= Duration::from_secs(12))
        };

        if need_scan {
            let devs = system::list_paired_devices();
            let mut s = self.shared.lock().unwrap();
            s.devices = devs;
            s.last_dev_scan = Some(Instant::now());
        } else {
            let mac_opt = {
                let s = self.shared.lock().unwrap();
                system::pick_device(&s.devices, &s.active_mac).map(|d| d.mac.clone())
            };
            if let Some(mac) = mac_opt {
                if let Some(fresh) = system::get_device_info(&mac, "") {
                    let mut s = self.shared.lock().unwrap();
                    if let Some(slot) = s.devices.iter_mut().find(|d| d.mac == fresh.mac) {
                        *slot = fresh;
                    }
                }
            }
        }

        let dev_opt = {
            let s = self.shared.lock().unwrap();
            system::pick_device(&s.devices, &s.active_mac).cloned()
        };

        if let Some(dev) = dev_opt {
            if dev.connected {
                let au = system::get_audio_status(&dev.mac);
                let (want_popup, want_notify) = {
                    let mut s = self.shared.lock().unwrap();
                    let newly = !s.prev_connected;
                    s.prev_connected = true;
                    if newly {
                        s.warned_low_bat = false;
                    }
                    s.audio = au.clone();
                    (newly && s.cfg.auto_popup, newly && !s.cfg.auto_popup && s.cfg.notifications)
                };
                let mut aap = self.aap.lock().unwrap();
                if aap.mac() != Some(dev.mac.as_str()) {
                    aap.start(&dev.mac);
                }
                drop(aap);
                self.write_state();
                if want_popup {
                    // Slight delay lets AAP populate L/R batteries before popover renders
                    thread::spawn(|| {
                        thread::sleep(Duration::from_millis(650));
                        system::launch_auto_popup();
                    });
                } else if want_notify {
                    system::notify(&dev.display_name(), &format!("Connected · {}", au.codec_label()));
                }
                return;
            }
        }

        // Disconnected path
        {
            let mut aap = self.aap.lock().unwrap();
            if aap.mac().is_some() {
                aap.stop();
            }
        }
        let au = AudioStatus {
            autoswitch_headset: system::get_autoswitch_headset(),
            ..Default::default()
        };
        {
            let mut s = self.shared.lock().unwrap();
            s.prev_connected = false;
            s.prev_in_ear_count = None;
            s.paused_players.clear();
            s.audio = au;
            s.aap_state = AAPState::default();
        }
        self.write_state();
    }

    fn handle_ipc(&self, cmd: &Value) -> Value {
        let action = cmd.get("action").and_then(Value::as_str).unwrap_or("");
        let (dev_opt, audio_now) = {
            let s = self.shared.lock().unwrap();
            (
                system::pick_device(&s.devices, &s.active_mac).cloned(),
                s.audio.clone(),
            )
        };

        match action {
            "get_state" => json!({ "ok": true, "state": self.build_snapshot() }),
            "refresh" => {
                self.refresh_once(true);
                json!({ "ok": true, "state": self.build_snapshot() })
            }
            "select_device" => {
                if let Some(mac) = cmd.get("mac").and_then(Value::as_str) {
                    let up = mac.to_ascii_uppercase();
                    {
                        let mut s = self.shared.lock().unwrap();
                        s.active_mac = up.clone();
                        s.cfg.preferred_mac = up;
                        s.prev_in_ear_count = None;
                        s.paused_players.clear();
                        system::save_config(&s.cfg);
                    }
                    self.aap.lock().unwrap().stop();
                    self.refresh_once(true);
                }
                json!({ "ok": true, "state": self.build_snapshot() })
            }
            "connect" => {
                let mac = cmd
                    .get("mac")
                    .and_then(Value::as_str)
                    .map(|s| s.to_string())
                    .or_else(|| dev_opt.as_ref().map(|d| d.mac.clone()))
                    .unwrap_or_default();
                if mac.is_empty() {
                    return json!({ "ok": false, "error": "No device" });
                }
                match system::connect_device(&mac) {
                    Ok(()) => {
                        let au = system::get_audio_status(&mac);
                        if !au.sink_name.is_empty() {
                            system::set_default_sink(&au.sink_name);
                        }
                        self.refresh_once(true);
                        json!({ "ok": true, "state": self.build_snapshot() })
                    }
                    Err(e) => json!({ "ok": false, "error": e }),
                }
            }
            "disconnect" => {
                let mac = cmd
                    .get("mac")
                    .and_then(Value::as_str)
                    .map(|s| s.to_string())
                    .or_else(|| dev_opt.as_ref().map(|d| d.mac.clone()))
                    .unwrap_or_default();
                if !mac.is_empty() {
                    self.aap.lock().unwrap().stop();
                    system::disconnect_device(&mac);
                    self.refresh_once(true);
                }
                json!({ "ok": true, "state": self.build_snapshot() })
            }
            "set_mode" => {
                let m = cmd.get("mode").and_then(Value::as_u64).unwrap_or(MODE_ANC as u64) as u8;
                let ok = self.aap.lock().unwrap().set_listening_mode(m);
                json!({ "ok": ok, "state": self.build_snapshot() })
            }
            "cycle_mode" => {
                let nxt = self.aap.lock().unwrap().cycle_listening_mode();
                if let (Some(m), Some(dev)) = (nxt, &dev_opt) {
                    let notif = self.shared.lock().unwrap().cfg.notifications;
                    if notif {
                        system::notify(&dev.display_name(), listening_mode_name(m));
                    }
                }
                json!({ "ok": nxt.is_some(), "mode": nxt, "state": self.build_snapshot() })
            }
            "set_mode_configs" => {
                let mask = cmd.get("mask").and_then(Value::as_u64).unwrap_or(0x0E) as u8;
                json!({ "ok": self.aap.lock().unwrap().set_listening_mode_configs(mask) })
            }
            "set_adaptive_strength" => {
                let v = cmd.get("value").and_then(Value::as_u64).unwrap_or(50) as u8;
                json!({ "ok": self.aap.lock().unwrap().set_auto_anc_strength(v) })
            }
            "set_chime_volume" => {
                let v = cmd.get("value").and_then(Value::as_u64).unwrap_or(100) as u8;
                json!({ "ok": self.aap.lock().unwrap().set_chime_volume(v) })
            }
            "set_conversation" => {
                let on = cmd.get("enabled").and_then(Value::as_bool).unwrap_or(false);
                json!({ "ok": self.aap.lock().unwrap().set_conversation_detect(on) })
            }
            "set_adaptive_volume" => {
                let on = cmd.get("enabled").and_then(Value::as_bool).unwrap_or(false);
                json!({ "ok": self.aap.lock().unwrap().set_adaptive_volume(on) })
            }
            "set_one_bud_anc" => {
                let on = cmd.get("enabled").and_then(Value::as_bool).unwrap_or(false);
                json!({ "ok": self.aap.lock().unwrap().set_one_bud_anc(on) })
            }
            "set_mic_mode" => {
                let m = cmd.get("mode").and_then(Value::as_u64).unwrap_or(0) as u8;
                json!({ "ok": self.aap.lock().unwrap().set_mic_mode(m) })
            }
            "set_auto_pause" => {
                let on = cmd.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                {
                    let mut s = self.shared.lock().unwrap();
                    s.cfg.auto_pause = on;
                    system::save_config(&s.cfg);
                }
                self.write_state();
                json!({ "ok": true })
            }
            "set_notifications" => {
                let on = cmd.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                {
                    let mut s = self.shared.lock().unwrap();
                    s.cfg.notifications = on;
                    system::save_config(&s.cfg);
                }
                self.write_state();
                json!({ "ok": true })
            }
            "set_auto_popup" => {
                let on = cmd.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                {
                    let mut s = self.shared.lock().unwrap();
                    s.cfg.auto_popup = on;
                    system::save_config(&s.cfg);
                }
                self.write_state();
                json!({ "ok": true })
            }
            "set_theme" => {
                let raw = cmd.get("theme").and_then(Value::as_str).unwrap_or("dark");
                let clean = if raw.eq_ignore_ascii_case("light") { "light" } else { "dark" };
                {
                    let mut s = self.shared.lock().unwrap();
                    s.cfg.theme = clean.to_string();
                    system::save_config(&s.cfg);
                }
                self.write_state();
                json!({ "ok": true, "state": self.build_snapshot() })
            }
            "set_codec" => {
                let prof = cmd.get("profile").and_then(Value::as_str).unwrap_or("a2dp-sink");
                let ok = system::set_card_profile(&audio_now.card_name, prof);
                self.refresh_once(false);
                json!({ "ok": ok, "state": self.build_snapshot() })
            }
            "set_default_sink" => {
                let ok = system::set_default_sink(&audio_now.sink_name);
                self.refresh_once(false);
                json!({ "ok": ok, "state": self.build_snapshot() })
            }
            "set_volume" => {
                let v = cmd.get("value").and_then(Value::as_u64).unwrap_or(50) as u8;
                json!({ "ok": system::set_sink_volume(&audio_now.sink_name, v) })
            }
            "toggle_mute" => {
                let ok = system::toggle_sink_mute(&audio_now.sink_name);
                self.refresh_once(false);
                json!({ "ok": ok, "state": self.build_snapshot() })
            }
            "set_mic_target" => {
                let Some(dev) = dev_opt else {
                    return json!({ "ok": false, "message": "No active device" });
                };
                let target = cmd.get("target").and_then(Value::as_str).unwrap_or("laptop");
                let res = if target == "airpods" {
                    system::switch_to_airpods_mic(&dev.mac)
                } else {
                    system::switch_to_laptop_mic(&dev.mac)
                };
                self.refresh_once(false);
                match res {
                    Ok(msg) => json!({ "ok": true, "message": msg, "state": self.build_snapshot() }),
                    Err(e) => json!({ "ok": false, "message": e, "state": self.build_snapshot() }),
                }
            }
            "set_mic_volume" => {
                let src = if audio_now.in_mic_profile() && !audio_now.source_name.is_empty() {
                    &audio_now.source_name
                } else {
                    &audio_now.default_source
                };
                let v = cmd.get("value").and_then(Value::as_u64).unwrap_or(80) as u8;
                json!({ "ok": system::set_source_volume(src, v) })
            }
            "toggle_mic_mute" => {
                let src = if audio_now.in_mic_profile() && !audio_now.source_name.is_empty() {
                    &audio_now.source_name
                } else {
                    &audio_now.default_source
                };
                let ok = system::toggle_source_mute(src);
                self.refresh_once(false);
                json!({ "ok": ok, "state": self.build_snapshot() })
            }
            "set_antihfp" => {
                let protect = cmd.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                let ok = system::set_autoswitch_headset(!protect);
                self.refresh_once(false);
                json!({ "ok": ok, "state": self.build_snapshot() })
            }
            _ => json!({ "ok": false, "error": format!("Unknown action: {action}") }),
        }
    }

    fn serve_ipc(self: Arc<Self>) {
        let dir = system::runtime_dir();
        let _ = fs::create_dir_all(&dir);
        let sock_path = system::sock_file();
        let _ = fs::remove_file(&sock_path);

        let Ok(listener) = UnixListener::bind(&sock_path) else {
            return;
        };
        let _ = fs::set_permissions(&sock_path, fs::Permissions::from_mode(0o600));
        let _ = listener.set_nonblocking(true);

        while !self.stop.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let me = self.clone();
                    thread::spawn(move || me.handle_client(stream));
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(40));
                }
                Err(_) => break,
            }
        }
        let _ = fs::remove_file(&sock_path);
    }

    fn handle_client(&self, stream: UnixStream) {
        let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
        let mut reader = BufReader::new(&stream);
        let mut line = String::new();
        if reader.read_line(&mut line).is_err() || line.trim().is_empty() {
            return;
        }
        let resp = match serde_json::from_str::<Value>(line.trim()) {
            Ok(val) => self.handle_ipc(&val),
            Err(e) => json!({ "ok": false, "error": e.to_string() }),
        };
        let mut writer = &stream;
        let _ = writer.write_all(format!("{resp}\n").as_bytes());
    }
}

static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);

extern "C" fn handle_signal(_sig: libc::c_int) {
    STOP_REQUESTED.store(true, Ordering::Relaxed);
}

fn main() {
    unsafe {
        libc::signal(libc::SIGTERM, handle_signal as *const () as libc::sighandler_t);
        libc::signal(libc::SIGINT, handle_signal as *const () as libc::sighandler_t);
    }

    let stop = Arc::new(AtomicBool::new(false));
    let daemon = Daemon::new(stop.clone());

    let ipc_daemon = daemon.clone();
    let ipc_thread = thread::spawn(move || ipc_daemon.serve_ipc());

    while !STOP_REQUESTED.load(Ordering::Relaxed) {
        daemon.refresh_once(false);
        for _ in 0..30 {
            if STOP_REQUESTED.load(Ordering::Relaxed) {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    stop.store(true, Ordering::Relaxed);
    daemon.aap.lock().unwrap().stop();
    let _ = ipc_thread.join();
}
