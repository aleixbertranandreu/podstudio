//! Full Windows AAP L2CAP (`PSM 0x1001`) client over `PodStudioAAP.sys` (`KmdfL2capChannel`).
//!
//! Mirrors `crates/podstudio-linux/src/l2cap.rs`:
//! - Handshake, extended H1/H2 features, notifications, Off-mode unlock (`0x34`)
//! - Exact 1% battery, optical ear detection, all control settings, on-chip rename
//! - Proximity key request (`proximity::REQUEST`) without ever logging keys
//! - Live Heart Rate (`heart::Monitor`) on AirPods Pro 3 / Powerbeats Pro 2
//! - Live Head-Tracking IMU (`motion::Tracker`) -> OpenTrack UDP + `PodStudioAPO.dll` shared memory

use crate::sound::Head;
#[cfg(windows)]
use podstudio_core::aap::{self, hex_string, init_sequence, PKT_REQUEST_NOTIFICATIONS};
use podstudio_core::aap::{
    build_control_packet, build_rename_packet, next_cycle_mode, CMD_ADAPTIVE_VOLUME,
    CMD_ALLOW_OFF_MODE, CMD_AUTO_ANC_STRENGTH, CMD_CHIME_VOLUME, CMD_CONVERSATION_DETECT,
    CMD_CROWN_DIRECTION, CMD_LISTENING_MODE, CMD_LISTENING_MODE_CONFIGS, CMD_MIC_MODE,
    CMD_ONE_BUD_ANC,
};
use podstudio_core::heart::{self, Ready};
use podstudio_core::motion::Tracker;
#[cfg(windows)]
use podstudio_core::proximity;
use podstudio_core::proximity::ProximityKeys;
use podstudio_core::{
    AAPState, CrownDirection, OpenTrackBridge, MODE_ADAPTIVE, MODE_ANC, MODE_OFF,
    MODE_TRANSPARENCY,
};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(windows)]
use crate::kmdf_bridge::{IoctlError, KmdfL2capChannel};

fn now_ts() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn ready_to_measure(st: &AAPState) -> Ready {
    match st.in_ear_count() {
        0 => Ready::NotWorn,
        _ if st.sharing.busy => Ready::InUse,
        _ => Ready::Yes,
    }
}

type OnChange = Arc<dyn Fn(AAPState) + Send + Sync>;
type OnKeys = Arc<dyn Fn(&str, ProximityKeys) + Send + Sync>;

#[cfg(windows)]
type Link = Arc<Mutex<Option<Arc<KmdfL2capChannel>>>>;
#[cfg(not(windows))]
type Link = Arc<Mutex<Option<()>>>;

fn report(
    order: &Mutex<()>,
    state: &Mutex<AAPState>,
    on_change: &OnChange,
    stopped: impl Fn() -> bool,
) {
    let _turn = order.lock().unwrap();
    if stopped() {
        return;
    }
    let now = state.lock().unwrap().clone();
    on_change(now);
}

#[derive(Clone, Default)]
pub struct PacketLog(Arc<Mutex<VecDeque<String>>>);

impl PacketLog {
    #[cfg(windows)]
    const CAPACITY: usize = 120;

    #[cfg(windows)]
    fn push(&self, dir: &str, bytes: &[u8]) {
        let shown = if proximity::is_keys(bytes) {
            &bytes[..6.min(bytes.len())]
        } else {
            bytes
        };
        let mut q = self.0.lock().unwrap();
        if q.len() >= Self::CAPACITY {
            q.pop_front();
        }
        q.push_back(format!("{dir} {}", hex_string(shown)));
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    fn clear(&self) {
        self.0.lock().unwrap().clear();
    }

    pub fn last(&self, n: usize) -> Vec<String> {
        let q = self.0.lock().unwrap();
        q.iter().skip(q.len().saturating_sub(n)).cloned().collect()
    }
}

#[cfg(windows)]
const SUBSCRIBE_WAIT: Duration = Duration::from_secs(2);
#[cfg(windows)]
const SUBSCRIBE_ATTEMPTS: u32 = 6;
#[cfg(windows)]
const KEY_ATTEMPTS: u32 = 3;
#[cfg(windows)]
const IMU_UI_INTERVAL: Duration = Duration::from_millis(100);

pub struct WinL2capAapClient {
    state: Arc<Mutex<AAPState>>,
    link: Link,
    #[cfg_attr(not(windows), allow(dead_code))]
    log: PacketLog,
    opentrack: Arc<Mutex<Option<OpenTrackBridge>>>,
    active_mac: Option<String>,
    stop_flag: Arc<AtomicBool>,
    on_change: OnChange,
    #[cfg_attr(not(windows), allow(dead_code))]
    on_keys: OnKeys,
    order: Arc<Mutex<()>>,
    heart: Arc<Mutex<heart::Monitor>>,
    motion: Arc<Mutex<Tracker>>,
    #[cfg_attr(not(windows), allow(dead_code))]
    head: Option<Arc<Head>>,
}

impl WinL2capAapClient {
    pub fn new(on_change: OnChange, on_keys: OnKeys, log: PacketLog) -> Self {
        Self {
            state: Arc::default(),
            link: Arc::default(),
            log,
            opentrack: Arc::new(Mutex::new(OpenTrackBridge::new("127.0.0.1:4242").ok())),
            active_mac: None,
            stop_flag: Arc::new(AtomicBool::new(true)),
            on_change,
            on_keys,
            order: Arc::default(),
            heart: Arc::default(),
            motion: Arc::default(),
            head: None,
        }
    }

    pub fn with_head(mut self, head: Arc<Head>) -> Self {
        self.head = Some(head);
        self
    }

    fn report(&self) {
        report(&self.order, &self.state, &self.on_change, || false);
    }

    pub fn mac(&self) -> Option<&str> {
        self.active_mac.as_deref()
    }

    pub fn state(&self) -> AAPState {
        self.state.lock().unwrap().clone()
    }

    #[cfg(windows)]
    pub fn start(&mut self, mac: &str, requires_off_unlock: bool) {
        use std::time::Instant;

        self.stop();
        let mac = mac.to_ascii_uppercase();
        self.active_mac = Some(mac.clone());
        let stop = Arc::new(AtomicBool::new(false));
        self.stop_flag = stop.clone();

        let state = Arc::new(Mutex::new(AAPState::default()));
        let link: Link = Arc::default();
        self.state = state.clone();
        self.link = link.clone();
        self.log.clear();
        *self.heart.lock().unwrap() = heart::Monitor::default();
        *self.motion.lock().unwrap() = Tracker::default();

        let log = self.log.clone();
        let opentrack = self.opentrack.clone();
        let on_change = self.on_change.clone();
        let on_keys = self.on_keys.clone();
        let order = self.order.clone();
        let heart = self.heart.clone();
        let motion = self.motion.clone();
        let head = self.head.clone();

        thread::spawn(move || {
            let publish = || report(&order, &state, &on_change, || stop.load(Ordering::Relaxed));

            while !stop.load(Ordering::Relaxed) {
                match KmdfL2capChannel::open_for_mac(&mac).and_then(|ch| {
                    ch.connect(&mac)?;
                    Ok(Arc::new(ch))
                }) {
                    Ok(ch) => {
                        *link.lock().unwrap() = Some(ch.clone());
                        {
                            let mut st = state.lock().unwrap();
                            st.aap_connected = true;
                            st.last_error.clear();
                            st.last_update_ts = now_ts();
                        }
                        publish();

                        for (pkt, delay_ms) in init_sequence(requires_off_unlock) {
                            if stop.load(Ordering::Relaxed) {
                                break;
                            }
                            if ch.send_aap(&pkt).is_ok() {
                                log.push("TX", &pkt);
                            }
                            thread::sleep(Duration::from_millis(delay_ms));
                        }

                        let mut got_battery = false;
                        let mut sub_attempts = 0u32;
                        let mut last_sub = Instant::now();
                        let mut got_keys = false;
                        let mut key_attempts = 0u32;
                        let mut last_imu_ui = Instant::now() - IMU_UI_INTERVAL;

                        if ch.send_aap(&proximity::PKT_REQUEST_KEYS).is_ok() {
                            log.push("TX", &proximity::PKT_REQUEST_KEYS);
                            key_attempts = 1;
                        }

                        let mut buf = [0u8; 2048];
                        while !stop.load(Ordering::Relaxed) {
                            match ch.recv_aap(&mut buf, 1_500) {
                                Ok(n) if n > 0 => {
                                    let pkt = &buf[..n];
                                    let now = now_ts();

                                    if let Some(keys) = ProximityKeys::parse(pkt) {
                                        got_keys = true;
                                        log.push("RX", pkt);
                                        on_keys(&mac, keys);
                                        continue;
                                    }

                                    // Motion / IMU sensor packets (opcode 0x17)
                                    let moved = motion.lock().unwrap().packet(pkt);
                                    if let Some(m) = moved {
                                        for out_pkt in m.send {
                                            let _ = ch.send_aap(&out_pkt);
                                        }
                                        if let Some((turn, speed)) = m.turn {
                                            if let Some(ref h) = head {
                                                h.write(turn, speed);
                                            }
                                        }
                                        if let Some(ang) = m.angles {
                                            let imu_snap = {
                                                let mut st = state.lock().unwrap();
                                                st.imu.enabled = true;
                                                st.imu.missing = false;
                                                st.imu.yaw_deg = ang.yaw;
                                                st.imu.pitch_deg = ang.pitch;
                                                st.imu.roll_deg = ang.roll;
                                                st.imu.seq = st.imu.seq.wrapping_add(1);
                                                st.imu.timestamp = now;
                                                st.imu.clone()
                                            };
                                            if let Ok(guard) = opentrack.lock() {
                                                if let Some(ref bridge) = *guard {
                                                    let _ = bridge.send_imu(&imu_snap);
                                                }
                                            }
                                            if last_imu_ui.elapsed() >= IMU_UI_INTERVAL {
                                                last_imu_ui = Instant::now();
                                                publish();
                                            }
                                        } else if motion.lock().unwrap().is_missing() {
                                            state.lock().unwrap().imu.missing = true;
                                            publish();
                                        }
                                        // Heart rate shares opcode 0x17 — also offer packet to heart monitor.
                                        if let Some(reply) = heart.lock().unwrap().packet(pkt, now)
                                        {
                                            for out_pkt in reply {
                                                let _ = ch.send_aap(&out_pkt);
                                            }
                                            state.lock().unwrap().heart =
                                                heart.lock().unwrap().view().clone();
                                            publish();
                                        }
                                        continue;
                                    }

                                    // Heart rate packets (in case motion didn't claim them)
                                    if let Some(reply) = heart.lock().unwrap().packet(pkt, now) {
                                        for out_pkt in reply {
                                            let _ = ch.send_aap(&out_pkt);
                                        }
                                        state.lock().unwrap().heart =
                                            heart.lock().unwrap().view().clone();
                                        publish();
                                        continue;
                                    }

                                    // Standard AAP frames
                                    let is_sensor = pkt.len() >= 6 && pkt[4] == 0x17 && pkt[5] == 0x00;
                                    if !is_sensor {
                                        log.push("RX", pkt);
                                    }
                                    if aap::is_battery(pkt) {
                                        got_battery = true;
                                    }
                                    let changed = {
                                        let mut st = state.lock().unwrap();
                                        aap::apply_packet(&mut st, pkt, now)
                                    };
                                    if changed {
                                        let ready = ready_to_measure(&state.lock().unwrap());
                                        let to_send = heart.lock().unwrap().tick(ready, now);
                                        for out_pkt in to_send {
                                            let _ = ch.send_aap(&out_pkt);
                                        }
                                        state.lock().unwrap().heart =
                                            heart.lock().unwrap().view().clone();
                                        publish();
                                    }
                                }
                                Ok(_) => break,
                                Err(IoctlError::TimedOut) => {
                                    if !got_battery
                                        && sub_attempts < SUBSCRIBE_ATTEMPTS
                                        && last_sub.elapsed() >= SUBSCRIBE_WAIT
                                    {
                                        sub_attempts += 1;
                                        last_sub = Instant::now();
                                        if ch.send_aap(&PKT_REQUEST_NOTIFICATIONS).is_ok() {
                                            log.push("TX", &PKT_REQUEST_NOTIFICATIONS);
                                        }
                                    }
                                    if !got_keys && key_attempts < KEY_ATTEMPTS {
                                        key_attempts += 1;
                                        if ch.send_aap(&proximity::PKT_REQUEST_KEYS).is_ok() {
                                            log.push("TX", &proximity::PKT_REQUEST_KEYS);
                                        }
                                    }
                                    let now = now_ts();
                                    let ready = ready_to_measure(&state.lock().unwrap());
                                    let to_send = heart.lock().unwrap().tick(ready, now);
                                    for out_pkt in to_send {
                                        let _ = ch.send_aap(&out_pkt);
                                    }
                                    let view = heart.lock().unwrap().view().clone();
                                    let heart_changed = {
                                        let mut st = state.lock().unwrap();
                                        let diff = st.heart != view;
                                        st.heart = view;
                                        diff
                                    };
                                    if heart_changed {
                                        publish();
                                    }
                                }
                                Err(IoctlError::Cancelled) => break,
                                Err(IoctlError::Other(err)) => {
                                    state.lock().unwrap().last_error = err;
                                    break;
                                }
                            }
                        }

                        *link.lock().unwrap() = None;
                        ch.disconnect();
                        {
                            let mut st = state.lock().unwrap();
                            st.aap_connected = false;
                            st.imu.enabled = false;
                            st.heart = Default::default();
                        }
                        publish();
                    }
                    Err(err) => {
                        {
                            let mut st = state.lock().unwrap();
                            st.aap_connected = false;
                            st.last_error = err;
                        }
                        publish();
                    }
                }

                for _ in 0..30 {
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    thread::sleep(Duration::from_millis(100));
                }
            }
        });
    }

    #[cfg(not(windows))]
    pub fn start(&mut self, mac: &str, _requires_off_unlock: bool) {
        self.active_mac = Some(mac.to_ascii_uppercase());
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        #[cfg(windows)]
        if let Some(ch) = self.link.lock().unwrap().take() {
            ch.cancel_pending();
            ch.disconnect();
        }
        #[cfg(not(windows))]
        {
            self.link.lock().unwrap().take();
        }
        self.active_mac = None;
        let mut st = self.state.lock().unwrap();
        let was = st.aap_connected;
        st.aap_connected = false;
        drop(st);
        if was {
            self.report();
        }
    }

    pub fn send_raw(&self, pkt: &[u8]) -> bool {
        #[cfg(windows)]
        {
            let ch = self.link.lock().unwrap().clone();
            let Some(ch) = ch else {
                return false;
            };
            let ok = ch.send_aap(pkt).is_ok();
            if ok {
                self.log.push("TX", pkt);
            }
            ok
        }
        #[cfg(not(windows))]
        {
            let _ = pkt;
            false
        }
    }

    pub fn send_control(&self, ident: u8, val: u8) -> bool {
        self.send_raw(&build_control_packet(ident, val))
    }

    pub fn set_listening_mode(&self, mode: u8) -> bool {
        if !matches!(mode, MODE_OFF | MODE_ANC | MODE_TRANSPARENCY | MODE_ADAPTIVE) {
            return false;
        }
        if mode == MODE_OFF {
            let _ = self.send_control(CMD_ALLOW_OFF_MODE, 0x01);
            thread::sleep(Duration::from_millis(40));
        }
        let ok = self.send_control(CMD_LISTENING_MODE, mode);
        if ok {
            self.state.lock().unwrap().listening_mode = Some(mode);
            self.report();
        }
        ok
    }

    pub fn cycle_listening_mode(&self, mask: u8) -> Option<u8> {
        let next = next_cycle_mode(&self.state(), mask)?;
        self.set_listening_mode(next).then_some(next)
    }

    pub fn set_press_modes(&self, mask: u8) -> bool {
        let clean = mask & 0x0F;
        if clean.count_ones() < 2 {
            return false;
        }
        self.send_control(CMD_LISTENING_MODE_CONFIGS, clean)
    }

    pub fn set_auto_anc_strength(&self, level: u8) -> bool {
        let v = level.min(100);
        let ok = self.send_control(CMD_AUTO_ANC_STRENGTH, v);
        if ok {
            self.state.lock().unwrap().auto_anc_strength = v;
            self.report();
        }
        ok
    }

    pub fn set_chime_volume(&self, level: u8) -> bool {
        let v = level.min(100);
        let ok = self.send_control(CMD_CHIME_VOLUME, v);
        if ok {
            self.state.lock().unwrap().chime_volume = v;
            self.report();
        }
        ok
    }

    pub fn set_conversation_detect(&self, enabled: bool) -> bool {
        let ok = self.send_control(CMD_CONVERSATION_DETECT, if enabled { 1 } else { 2 });
        if ok {
            let mut st = self.state.lock().unwrap();
            st.conversation_detect = Some(enabled);
            if !enabled {
                st.speaking_detected = false;
            }
            drop(st);
            self.report();
        }
        ok
    }

    pub fn set_adaptive_volume(&self, enabled: bool) -> bool {
        let ok = self.send_control(CMD_ADAPTIVE_VOLUME, if enabled { 1 } else { 2 });
        if ok {
            self.state.lock().unwrap().adaptive_volume = Some(enabled);
            self.report();
        }
        ok
    }

    pub fn set_one_bud_anc(&self, enabled: bool) -> bool {
        let ok = self.send_control(CMD_ONE_BUD_ANC, if enabled { 1 } else { 2 });
        if ok {
            self.state.lock().unwrap().one_bud_anc = Some(enabled);
            self.report();
        }
        ok
    }

    pub fn set_mic_mode(&self, mode: u8) -> bool {
        if mode > 2 {
            return false;
        }
        let ok = self.send_control(CMD_MIC_MODE, mode);
        if ok {
            self.state.lock().unwrap().mic_mode = Some(mode);
            self.report();
        }
        ok
    }

    pub fn set_crown_direction(&self, dir: CrownDirection) -> bool {
        let ok = self.send_control(CMD_CROWN_DIRECTION, dir as u8);
        if ok {
            self.state.lock().unwrap().crown_direction = Some(dir);
            self.report();
        }
        ok
    }

    pub fn rename_device(&self, new_name: &str) -> bool {
        let Some(pkt) = build_rename_packet(new_name) else {
            return false;
        };
        let ok = self.send_raw(&pkt);
        if ok {
            self.state.lock().unwrap().device_name = new_name.trim().to_string();
            self.report();
        }
        ok
    }

    pub fn set_head_tracking(&self, enabled: bool) -> bool {
        let packets = self.motion.lock().unwrap().set(enabled);
        let mut ok = true;
        for pkt in packets {
            if !self.send_raw(&pkt) {
                ok = false;
            }
        }
        {
            let mut st = self.state.lock().unwrap();
            st.imu.enabled = enabled && ok;
            if !enabled {
                st.imu.missing = false;
            }
        }
        self.report();
        ok
    }

    pub fn follow_for_sound(&self, enabled: bool) {
        let packets = self.motion.lock().unwrap().set_sound(enabled);
        for pkt in packets {
            let _ = self.send_raw(&pkt);
        }
    }

    pub fn set_opentrack(&self, enabled: bool, target: Option<&str>) -> bool {
        if let Ok(mut guard) = self.opentrack.lock() {
            if let Some(t) = target {
                if let Ok(mut b) = OpenTrackBridge::new(t) {
                    b.enabled = enabled;
                    *guard = Some(b);
                } else {
                    return false;
                }
            } else if let Some(ref mut b) = *guard {
                b.enabled = enabled;
            }
        }
        {
            let mut st = self.state.lock().unwrap();
            st.imu.opentrack_enabled = enabled;
            if let Some(t) = target {
                st.imu.opentrack_target = t.to_string();
            }
        }
        self.report();
        true
    }

    pub fn set_heart_rate(&self, enabled: bool) -> bool {
        let ready = ready_to_measure(&self.state.lock().unwrap());
        let packets = self.heart.lock().unwrap().set(enabled, ready, now_ts());
        let mut ok = true;
        for pkt in packets {
            if !self.send_raw(&pkt) {
                ok = false;
            }
        }
        self.state.lock().unwrap().heart = self.heart.lock().unwrap().view().clone();
        self.report();
        ok
    }
}

impl Drop for WinL2capAapClient {
    fn drop(&mut self) {
        self.stop();
    }
}
