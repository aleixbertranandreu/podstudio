//! The headphones' control channel on Windows, through `PodStudioAAP.sys`.
//!
//! The same conversation as `crates/podstudio-linux/src/l2cap.rs`, over the driver instead of
//! a socket. What's particular to Windows stays behind `Channel`, so the rest can be tested
//! anywhere.

use crate::kmdf_bridge::IoctlError;
use crate::sound::Head;
use podstudio_core::aap::{
    self, build_control_packet, build_rename_packet, hex_string, init_sequence, next_cycle_mode,
    CMD_ADAPTIVE_VOLUME, CMD_ALLOW_OFF_MODE, CMD_AUTO_ANC_STRENGTH, CMD_CHIME_VOLUME,
    CMD_CONVERSATION_DETECT, CMD_CROWN_DIRECTION, CMD_LISTENING_MODE, CMD_LISTENING_MODE_CONFIGS,
    CMD_MIC_MODE, CMD_ONE_BUD_ANC, PKT_REQUEST_NOTIFICATIONS,
};
use podstudio_core::heart::{self, Ready};
use podstudio_core::motion::Tracker;
use podstudio_core::proximity::{self, ProximityKeys};
use podstudio_core::sharing::{Activity, Address, Turns};
use podstudio_core::{
    AAPState, CrownDirection, OpenTrackBridge, MODE_ADAPTIVE, MODE_ANC, MODE_OFF,
    MODE_TRANSPARENCY,
};
use std::collections::VecDeque;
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

fn ready_to_measure(st: &AAPState) -> Ready {
    match st.in_ear_count() {
        0 => Ready::NotWorn,
        _ if st.sharing.busy => Ready::InUse,
        _ => Ready::Yes,
    }
}

/// An open connection to the headphones. Sending never waits for a receive.
pub trait Channel: Send + Sync {
    fn send(&self, pkt: &[u8]) -> Result<(), String>;
    fn recv(&self, buf: &mut [u8], timeout: Duration) -> Result<usize, IoctlError>;
    /// Ends it, and wakes whoever is receiving.
    fn close(&self);
}

/// Connects to the headphones with this address.
pub type Opener = Arc<dyn Fn(&str) -> Result<Arc<dyn Channel>, String> + Send + Sync>;

#[cfg(windows)]
fn open_driver(mac: &str) -> Result<Arc<dyn Channel>, String> {
    let channel = crate::kmdf_bridge::KmdfL2capChannel::open_for_mac(mac)?;
    channel.connect(mac)?;
    Ok(Arc::new(channel))
}

#[cfg(not(windows))]
fn open_driver(_mac: &str) -> Result<Arc<dyn Channel>, String> {
    Err("only available on Windows".into())
}

type OnChange = Arc<dyn Fn(AAPState) + Send + Sync>;
/// Called with the address of the headphones that sent their keys.
type OnKeys = Arc<dyn Fn(&str, ProximityKeys) + Send + Sync>;
type Link = Arc<Mutex<Option<Arc<dyn Channel>>>>;

/// Reports the state as it is now. Several threads do this: taking the state and reporting
/// it in one go keeps an old one from arriving after a newer one.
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

/// The last packets, for bug reports.
#[derive(Clone, Default)]
pub struct PacketLog(Arc<Mutex<VecDeque<String>>>);

impl PacketLog {
    const CAPACITY: usize = 120;

    fn push(&self, dir: &str, bytes: &[u8]) {
        // The keys follow the headphones around: only their header is logged.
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

    fn clear(&self) {
        self.0.lock().unwrap().clear();
    }

    pub fn last(&self, n: usize) -> Vec<String> {
        let q = self.0.lock().unwrap();
        q.iter().skip(q.len().saturating_sub(n)).cloned().collect()
    }
}

/// Room for the longest message: the description of the heart rate sensor takes over 900 bytes.
const ROOM: usize = crate::kmdf_bridge::PODSTUDIO_AAP_MTU as usize;
const RECV_WAIT: Duration = Duration::from_millis(1_500);
const SUBSCRIBE_WAIT: Duration = Duration::from_secs(2);
const SUBSCRIBE_ATTEMPTS: u32 = 6;
const KEY_ATTEMPTS: u32 = 3;
const IMU_UI_INTERVAL: Duration = Duration::from_millis(100);

pub struct WinL2capAapClient {
    open: Opener,
    state: Arc<Mutex<AAPState>>,
    link: Link,
    log: PacketLog,
    opentrack: Arc<Mutex<Option<OpenTrackBridge>>>,
    active_mac: Option<String>,
    stop_flag: Arc<AtomicBool>,
    on_change: OnChange,
    on_keys: OnKeys,
    /// Held while reporting a change; see `report`.
    order: Arc<Mutex<()>>,
    heart: Arc<Mutex<heart::Monitor>>,
    motion: Arc<Mutex<Tracker>>,
    /// Where the head points, for Spatial Audio.
    head: Option<Arc<Head>>,
    /// What this computer plays. It outlives the connection.
    activity: Arc<Mutex<Activity>>,
    turns: Arc<Mutex<Turns>>,
}

impl WinL2capAapClient {
    pub fn new(on_change: OnChange, on_keys: OnKeys, log: PacketLog) -> Self {
        Self {
            open: Arc::new(open_driver),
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
            activity: Arc::new(Mutex::new(Activity::IDLE)),
            turns: Arc::default(),
        }
    }

    /// Leaves in `head` where the head points, while `follow_for_sound`.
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

    pub fn start(&mut self, mac: &str, requires_off_unlock: bool) {
        self.stop();
        let mac = mac.to_ascii_uppercase();
        self.active_mac = Some(mac.clone());
        self.stop_flag = Arc::default();
        self.state = Arc::default();
        self.link = Arc::default();
        self.heart = Arc::default();
        self.motion = Arc::default();
        self.turns = Arc::default();
        self.log.clear();
        // The OpenTrack choice outlives the connection.
        let sending = self.opentrack.lock().unwrap().as_ref().is_some_and(|b| b.enabled);
        self.state.lock().unwrap().imu.opentrack_enabled = sending;

        let session = Session {
            open: self.open.clone(),
            mac,
            requires_off_unlock,
            stop: self.stop_flag.clone(),
            state: self.state.clone(),
            link: self.link.clone(),
            log: self.log.clone(),
            opentrack: self.opentrack.clone(),
            on_change: self.on_change.clone(),
            on_keys: self.on_keys.clone(),
            order: self.order.clone(),
            heart: self.heart.clone(),
            motion: self.motion.clone(),
            head: self.head.clone(),
            activity: self.activity.clone(),
            turns: self.turns.clone(),
        };
        thread::spawn(move || session.run());
    }

    pub fn stop(&mut self) {
        // The headphones would go on measuring for the next device.
        let quiet = self.heart.lock().unwrap().set(false, Ready::Yes, now_ts());
        for pkt in quiet {
            self.send_raw(&pkt);
        }
        self.stop_flag.store(true, Ordering::Relaxed);
        let link = self.link.lock().unwrap().take();
        if let Some(channel) = link {
            channel.close();
        }
        self.active_mac = None;
        {
            let mut st = self.state.lock().unwrap();
            if !std::mem::replace(&mut st.aap_connected, false) {
                return;
            }
            st.heart = Default::default();
            st.sharing = Default::default();
        }
        self.report();
    }

    pub fn send_raw(&self, pkt: &[u8]) -> bool {
        let Some(channel) = self.link.lock().unwrap().clone() else {
            return false;
        };
        let ok = channel.send(pkt).is_ok();
        if ok {
            self.log.push("TX", pkt);
        }
        ok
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

    /// Tells the other devices what this computer plays, and takes the headphones if it's
    /// this computer's turn.
    pub fn set_activity(&self, now: Activity) {
        let send = {
            let mut activity = self.activity.lock().unwrap();
            *activity = now;
            self.turns.lock().unwrap().set_here(now)
        };
        for pkt in send {
            self.send_raw(&pkt);
        }
    }

    /// Follows the head, from where it points now.
    pub fn set_head_tracking(&self, enabled: bool) -> bool {
        // Like the heart rate, they only send it to whoever is using them.
        let claim = enabled.then(|| self.turns.lock().unwrap().claim()).flatten();
        let send = self.motion.lock().unwrap().set(enabled);
        let mut ok = true;
        for pkt in claim.into_iter().chain(send) {
            ok &= self.send_raw(&pkt);
        }
        if !ok && enabled {
            self.motion.lock().unwrap().set(false);
        }
        {
            let mut st = self.state.lock().unwrap();
            st.imu.enabled = enabled && ok;
            (st.imu.seq, st.imu.missing) = (0, false);
        }
        self.report();
        ok
    }

    /// Follows the head to keep the sound in place. It doesn't take the headphones: there's
    /// sound for them here already.
    pub fn follow_for_sound(&self, on: bool) {
        let send = {
            let mut motion = self.motion.lock().unwrap();
            // They've said they can't.
            if self.link.lock().unwrap().is_none() || (on && motion.is_missing()) {
                return;
            }
            motion.set_sound(on)
        };
        for pkt in send {
            self.send_raw(&pkt);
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

    /// Starts or stops measuring the heart rate.
    pub fn set_heart_rate(&self, on: bool) -> bool {
        if self.link.lock().unwrap().is_none() {
            return false;
        }
        let ready = ready_to_measure(&self.state.lock().unwrap());
        let (mut send, view) = {
            let mut heart = self.heart.lock().unwrap();
            (heart.set(on, ready, now_ts()), heart.view().clone())
        };
        if on && !send.is_empty() {
            send.splice(..0, self.turns.lock().unwrap().claim());
        }
        let ok = send.iter().all(|pkt| self.send_raw(pkt));
        self.state.lock().unwrap().heart = view;
        self.report();
        ok
    }
}

impl Drop for WinL2capAapClient {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Session {
    open: Opener,
    mac: String,
    requires_off_unlock: bool,
    stop: Arc<AtomicBool>,
    state: Arc<Mutex<AAPState>>,
    link: Link,
    log: PacketLog,
    opentrack: Arc<Mutex<Option<OpenTrackBridge>>>,
    on_change: OnChange,
    on_keys: OnKeys,
    order: Arc<Mutex<()>>,
    heart: Arc<Mutex<heart::Monitor>>,
    motion: Arc<Mutex<Tracker>>,
    head: Option<Arc<Head>>,
    activity: Arc<Mutex<Activity>>,
    turns: Arc<Mutex<Turns>>,
}

/// This computer's Bluetooth address.
fn own_address() -> Address {
    #[cfg(windows)]
    {
        use windows::Devices::Bluetooth::BluetoothAdapter;
        let address = BluetoothAdapter::GetDefaultAsync()
            .and_then(|op| op.get())
            .and_then(|adapter| adapter.BluetoothAddress())
            .unwrap_or(0);
        let [_, _, address @ ..] = address.to_be_bytes();
        address
    }
    #[cfg(not(windows))]
    Address::default()
}

impl Session {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Changes the state and reports it, unless the session was stopped.
    fn update(&self, change: impl FnOnce(&mut AAPState)) {
        if self.stopped() {
            return;
        }
        change(&mut self.state.lock().unwrap());
        report(&self.order, &self.state, &self.on_change, || self.stopped());
    }

    fn send(&self, channel: &dyn Channel, pkt: &[u8]) {
        if channel.send(pkt).is_ok() {
            self.log.push("TX", pkt);
        }
    }

    fn run(self) {
        while !self.stopped() {
            match (self.open)(&self.mac) {
                Ok(channel) => self.serve(channel),
                Err(err) => self.update(|st| {
                    st.aap_connected = false;
                    st.last_error = err;
                }),
            }
            for _ in 0..30 {
                if self.stopped() {
                    return;
                }
                thread::sleep(Duration::from_millis(100));
            }
        }
    }

    fn serve(&self, channel: Arc<dyn Channel>) {
        {
            let activity = self.activity.lock().unwrap();
            *self.turns.lock().unwrap() = Turns::new(own_address(), *activity);
        }
        *self.link.lock().unwrap() = Some(channel.clone());
        let channel = &*channel;
        self.update(|st| {
            st.aap_connected = true;
            st.last_error.clear();
            st.last_update_ts = now_ts();
        });

        for (pkt, delay_ms) in init_sequence(self.requires_off_unlock) {
            if self.stopped() {
                break;
            }
            self.send(channel, &pkt);
            thread::sleep(Duration::from_millis(delay_ms));
        }

        let mut buf = [0u8; ROOM];
        // Right after connecting they sometimes ignore the subscription. Without it there's
        // no battery and no ear detection until the next connection.
        let mut subscribed = false;
        let mut asked = Instant::now();
        let mut attempts = 1;
        // Asked for every time: a factory reset changes them.
        let mut has_keys = false;
        let mut key_attempts = 0;
        let mut last_imu: Option<Instant> = None;
        let mut error = String::new();
        while !self.stopped() {
            self.beat(channel, None);
            if !subscribed && attempts < SUBSCRIBE_ATTEMPTS && asked.elapsed() > SUBSCRIBE_WAIT {
                self.send(channel, &PKT_REQUEST_NOTIFICATIONS);
                asked = Instant::now();
                attempts += 1;
            }
            if subscribed
                && !has_keys
                && key_attempts < KEY_ATTEMPTS
                && (key_attempts == 0 || asked.elapsed() > SUBSCRIBE_WAIT)
            {
                self.send(channel, &proximity::PKT_REQUEST_KEYS);
                asked = Instant::now();
                key_attempts += 1;
            }
            let pkt = match channel.recv(&mut buf, RECV_WAIT) {
                Ok(0) => break,
                Ok(n) => &buf[..n.min(ROOM)],
                Err(IoctlError::TimedOut) => continue,
                Err(IoctlError::Cancelled) => break,
                Err(IoctlError::Other(err)) => {
                    error = err;
                    break;
                }
            };
            if let Some(keys) = ProximityKeys::parse(pkt) {
                has_keys = true;
                if !self.stopped() {
                    (self.on_keys)(&self.mac, keys);
                }
            }
            subscribed |= aap::is_battery(pkt);
            // Both look at the list of sensors.
            let followed = self.follow(channel, pkt, &mut last_imu);
            if !self.beat(channel, Some(pkt)) && !followed {
                self.on_packet(pkt);
                self.take_turns(channel, pkt);
            }
        }

        *self.link.lock().unwrap() = None;
        channel.close();
        self.update(|st| {
            st.aap_connected = false;
            st.last_error = error;
            // The headphones forget the stream when the link drops.
            st.imu.enabled = false;
            st.heart = Default::default();
            st.sharing = Default::default();
        });
    }

    /// Moves the heart rate along, with a packet or without. True if the packet was only that.
    fn beat(&self, channel: &dyn Channel, pkt: Option<&[u8]>) -> bool {
        let ready = ready_to_measure(&self.state.lock().unwrap());
        let (send, view) = {
            let mut heart = self.heart.lock().unwrap();
            let mut send = match pkt {
                Some(pkt) => heart.packet(pkt, now_ts()),
                None => Some(heart.tick(ready, now_ts())),
            };
            // They only measure for the device that has them.
            if ready == Ready::Yes && heart.is_wanted() {
                if let Some(send) = send.as_mut().filter(|s| !s.is_empty()) {
                    send.splice(..0, self.turns.lock().unwrap().claim());
                }
            }
            (send, heart.view().clone())
        };
        let mine = send.is_some();
        for pkt in send.into_iter().flatten() {
            self.send(channel, &pkt);
        }
        let changed = self.state.lock().unwrap().heart != view;
        if changed {
            self.update(|st| st.heart = view);
        }
        mine
    }

    /// Agrees with the other devices on who has the headphones.
    fn take_turns(&self, channel: &dyn Channel, pkt: &[u8]) {
        let (send, view) = {
            let mut turns = self.turns.lock().unwrap();
            (turns.packet(pkt), turns.view().clone())
        };
        for pkt in send {
            self.send(channel, &pkt);
        }
        let changed = self.state.lock().unwrap().sharing != view;
        if changed {
            self.update(|st| st.sharing = view);
        }
    }

    fn on_packet(&self, pkt: &[u8]) {
        self.log.push("RX", pkt);
        let changed = aap::apply_packet(&mut self.state.lock().unwrap(), pkt, now_ts());
        if changed {
            self.update(|_| {});
        }
    }

    /// Follows the head. True if the packet was only that. What it measures isn't logged.
    fn follow(&self, channel: &dyn Channel, pkt: &[u8], shown: &mut Option<Instant>) -> bool {
        let (moved, missing) = {
            let mut motion = self.motion.lock().unwrap();
            (motion.packet(pkt), motion.is_missing())
        };
        let Some(moved) = moved else { return false };
        for pkt in moved.send {
            self.send(channel, &pkt);
        }
        if let (Some(head), Some((turn, speed))) = (&self.head, moved.turn) {
            head.write(turn, speed);
        }
        let imu = {
            let mut st = self.state.lock().unwrap();
            let news = std::mem::replace(&mut st.imu.missing, missing) != missing;
            if let Some(to) = moved.angles.filter(|_| st.imu.enabled) {
                (st.imu.yaw_deg, st.imu.pitch_deg, st.imu.roll_deg) = (to.yaw, to.pitch, to.roll);
                st.imu.seq = st.imu.seq.wrapping_add(1);
                st.imu.timestamp = now_ts();
            } else if !news {
                return true;
            }
            st.imu.clone()
        };
        if let Some(bridge) = self.opentrack.lock().unwrap().as_ref().filter(|_| !missing) {
            let _ = bridge.send_imu(&imu);
        }
        if shown.is_none_or(|t| t.elapsed() >= IMU_UI_INTERVAL) {
            *shown = Some(Instant::now());
            self.update(|_| {});
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    /// The headphones: they say what the test sends, and keep what they're told.
    struct Fake {
        says: Mutex<mpsc::Receiver<Vec<u8>>>,
        told: Mutex<Vec<Vec<u8>>>,
        closed: AtomicBool,
    }

    impl Channel for Fake {
        fn send(&self, pkt: &[u8]) -> Result<(), String> {
            self.told.lock().unwrap().push(pkt.to_vec());
            Ok(())
        }
        fn recv(&self, buf: &mut [u8], _: Duration) -> Result<usize, IoctlError> {
            if self.closed.load(Ordering::Relaxed) {
                return Err(IoctlError::Cancelled);
            }
            match self.says.lock().unwrap().recv_timeout(Duration::from_millis(20)) {
                Ok(pkt) => {
                    buf[..pkt.len()].copy_from_slice(&pkt);
                    Ok(pkt.len())
                }
                Err(_) => Err(IoctlError::TimedOut),
            }
        }
        fn close(&self) {
            self.closed.store(true, Ordering::Relaxed);
        }
    }

    fn until(what: &str, done: impl Fn() -> bool) {
        for _ in 0..500 {
            if done() {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("never happened: {what}");
    }

    #[test]
    fn talks_to_the_headphones_and_hangs_up() {
        let (say, says) = mpsc::channel();
        let fake = Arc::new(Fake {
            says: Mutex::new(says),
            told: Mutex::default(),
            closed: AtomicBool::new(false),
        });
        let mut client =
            WinL2capAapClient::new(Arc::new(|_| {}), Arc::new(|_, _| {}), PacketLog::default());
        let channel = fake.clone();
        client.open = Arc::new(move |_| Ok(channel.clone()));
        client.start("aa:bb:cc:dd:ee:ff", false);
        assert_eq!(client.mac(), Some("AA:BB:CC:DD:EE:FF"));
        until("connected", || client.state().aap_connected);

        // Both in the ears, and then a mode.
        say.send(vec![4, 0, 4, 0, 6, 0, 0, 0]).unwrap();
        until("worn", || client.state().in_ear_count() == 2);
        say.send(vec![4, 0, 4, 0, 9, 0, 0x0D, 2, 0, 0, 0]).unwrap();
        until("mode", || client.state().listening_mode == Some(MODE_ANC));

        // The list of sensors reaches the heart rate and the head at once. Each has its own
        // lock, and taking one twice stops everything.
        assert!(client.set_heart_rate(true));
        assert!(client.set_head_tracking(true));
        let sensors = [4, 0, 4, 0, 0x17, 0, 0, 0, 0x10, 0, 2, 0, 0x22, 0];
        say.send(sensors.to_vec()).unwrap();
        say.send(vec![4, 0, 4, 0, 9, 0, 0x0D, 3, 0, 0, 0]).unwrap();
        until("still answering", || client.state().listening_mode == Some(MODE_TRANSPARENCY));
        assert!(client.set_listening_mode(MODE_ANC));
        let told = fake.told.lock().unwrap().clone();
        assert!(told.contains(&build_control_packet(CMD_LISTENING_MODE, MODE_ANC).to_vec()));

        client.stop();
        assert!(fake.closed.load(Ordering::Relaxed));
        assert!(!client.state().aap_connected);
        assert!(!client.set_listening_mode(MODE_ANC));
    }
}
