//! Native Linux `AF_BLUETOOTH` / `BTPROTO_L2CAP` (`PSM 0x1001`) AAP transport.

use podstudio_core::aap::{
    self, build_control_packet,
    build_rename_packet, hex_string, init_sequence, next_cycle_mode, AAP_PSM,
    CMD_ADAPTIVE_VOLUME, CMD_ALLOW_OFF_MODE, CMD_AUTO_ANC_STRENGTH, CMD_CHIME_VOLUME,
    CMD_CONVERSATION_DETECT, CMD_CROWN_DIRECTION, CMD_LISTENING_MODE,
    CMD_LISTENING_MODE_CONFIGS, CMD_MIC_MODE, CMD_ONE_BUD_ANC,
    PKT_REQUEST_NOTIFICATIONS,
};
use crate::mic::StereoMic;
use podstudio_core::heart::{self, Ready};
use crate::spatial::Head;
use podstudio_core::motion::Tracker;
use podstudio_core::sharing::{Activity, Address, Turns};
use podstudio_core::proximity::{self, ProximityKeys};
use podstudio_core::{
    AAPState, CrownDirection, OpenTrackBridge, MODE_ADAPTIVE,
    MODE_ANC, MODE_OFF, MODE_TRANSPARENCY,
};
use std::collections::VecDeque;
use std::io;
use std::os::unix::io::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[repr(C)]
struct SockAddrL2 {
    l2_family: libc::sa_family_t,
    l2_psm: u16,
    l2_bdaddr: [u8; 6],
    l2_cid: u16,
    l2_bdaddr_type: u8,
}

fn now_ts() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

pub fn parse_bdaddr(mac: &str) -> Option<[u8; 6]> {
    let parts: Vec<&str> = mac.trim().split(':').collect();
    if parts.len() != 6 {
        return None;
    }
    let mut addr = [0u8; 6];
    for (i, part) in parts.iter().rev().enumerate() {
        addr[i] = u8::from_str_radix(part, 16).ok()?;
    }
    Some(addr)
}

fn set_socket_timeout(fd: libc::c_int, secs: i64) {
    let tv = libc::timeval {
        tv_sec: secs,
        tv_usec: 0,
    };
    unsafe {
        libc::setsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_RCVTIMEO,
            (&tv as *const libc::timeval).cast(),
            std::mem::size_of::<libc::timeval>() as libc::socklen_t,
        );
        libc::setsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_SNDTIMEO,
            (&tv as *const libc::timeval).cast(),
            std::mem::size_of::<libc::timeval>() as libc::socklen_t,
        );
    }
}

fn ready_to_measure(st: &AAPState) -> Ready {
    match st.in_ear_count() {
        0 => Ready::NotWorn,
        _ if st.sharing.busy => Ready::InUse,
        _ => Ready::Yes,
    }
}

fn connect_l2cap(mac: &str) -> io::Result<OwnedFd> {
    connect_psm(mac, AAP_PSM, Some(AAP_ROOM))
}

/// The longest message taken from the headphones. They leave out the sensors that take more
/// to describe, and the heart rate one takes over 900 bytes: Linux takes 672 by default.
const AAP_ROOM: u16 = 2048;

/// `struct l2cap_options` in the kernel.
#[repr(C)]
#[derive(Default)]
struct L2capOptions {
    omtu: u16,
    imtu: u16,
    flush_to: u16,
    mode: u8,
    fcs: u8,
    max_tx: u8,
    txwin_size: u16,
}

/// Call it before connecting.
fn set_room(fd: libc::c_int, room: u16) -> io::Result<()> {
    const SOL_L2CAP: libc::c_int = 6;
    const L2CAP_OPTIONS: libc::c_int = 1;
    let mut options = L2capOptions::default();
    let mut len = std::mem::size_of::<L2capOptions>() as libc::socklen_t;
    let at = (&mut options as *mut L2capOptions).cast::<libc::c_void>();
    if unsafe { libc::getsockopt(fd, SOL_L2CAP, L2CAP_OPTIONS, at, &mut len) } < 0 {
        return Err(io::Error::last_os_error());
    }
    options.imtu = room;
    let at = (&options as *const L2capOptions).cast::<libc::c_void>();
    if unsafe { libc::setsockopt(fd, SOL_L2CAP, L2CAP_OPTIONS, at, len) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// `room` is the longest message to take, if the usual one won't do.
pub(crate) fn connect_psm(mac: &str, psm: u16, room: Option<u16>) -> io::Result<OwnedFd> {
    let bdaddr = parse_bdaddr(mac)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid Bluetooth MAC"))?;
    let raw_fd = unsafe { libc::socket(libc::AF_BLUETOOTH, libc::SOCK_SEQPACKET, 0) };
    if raw_fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };
    set_socket_timeout(fd.as_raw_fd(), 4);
    if let Some(Err(err)) = room.map(|room| set_room(fd.as_raw_fd(), room)) {
        // Everything but the heart rate works without it.
        eprintln!("[aap] longer messages: {err}");
    }

    let addr = SockAddrL2 {
        l2_family: libc::AF_BLUETOOTH as libc::sa_family_t,
        l2_psm: psm.to_le(),
        l2_bdaddr: bdaddr,
        l2_cid: 0,
        l2_bdaddr_type: 0,
    };
    let rc = unsafe {
        libc::connect(
            fd.as_raw_fd(),
            (&addr as *const SockAddrL2).cast(),
            std::mem::size_of::<SockAddrL2>() as libc::socklen_t,
        )
    };
    if rc < 0 {
        return Err(io::Error::last_os_error());
    }
    set_socket_timeout(fd.as_raw_fd(), 2);
    Ok(fd)
}

/// This computer's address, as the headphones know it.
fn own_address(fd: libc::c_int) -> Option<Address> {
    let mut addr: SockAddrL2 = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<SockAddrL2>() as libc::socklen_t;
    let rc = unsafe { libc::getsockname(fd, (&mut addr as *mut SockAddrL2).cast(), &mut len) };
    let mut own = addr.l2_bdaddr;
    own.reverse();
    (rc == 0 && addr.l2_family == libc::AF_BLUETOOTH as libc::sa_family_t).then_some(own)
}

fn send_fd(fd: libc::c_int, data: &[u8]) -> io::Result<()> {
    let n = unsafe { libc::send(fd, data.as_ptr().cast(), data.len(), 0) };
    if n < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

type OnChange = Arc<dyn Fn(AAPState) + Send + Sync>;
/// Called with the address of the headphones that sent their keys.
type OnKeys = Arc<dyn Fn(&str, ProximityKeys) + Send + Sync>;
type Link = Arc<Mutex<Option<Arc<OwnedFd>>>>;

/// Reports the state as it is now. Several threads do this: taking the state and reporting
/// it in one go keeps an old one from arriving after a newer one.
fn report(order: &Mutex<()>, state: &Mutex<AAPState>, on_change: &OnChange, stopped: impl Fn() -> bool) {
    let _turn = order.lock().unwrap();
    if stopped() {
        return;
    }
    let now = state.lock().unwrap().clone();
    on_change(now);
}

/// Recent packets, readable without going through the client (and its lock).
#[derive(Clone, Default)]
pub struct PacketLog(Arc<Mutex<VecDeque<String>>>);

impl PacketLog {
    const CAPACITY: usize = 120;

    fn push(&self, dir: &str, bytes: &[u8]) {
        // This log is shown and shared: keys never get here.
        let shown = if proximity::is_keys(bytes) { &bytes[..6] } else { bytes };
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

/// How long to wait for the battery, which they send as soon as they accept the subscription.
const SUBSCRIBE_WAIT: Duration = Duration::from_secs(2);
const SUBSCRIBE_ATTEMPTS: u32 = 6;
/// Not every model hands over its keys: don't insist.
const KEY_ATTEMPTS: u32 = 3;

/// How often head-tracking frames (about 100 a second) reach the UI.
/// OpenTrack still gets every frame.
const IMU_UI_INTERVAL: Duration = Duration::from_millis(100);

/// AAP connection to one pair of headphones, kept alive by a worker thread.
///
/// Each `start` gets its own state and link, so a worker that is still winding
/// down can't touch the next session. That also means `stop` never has to wait.
pub struct L2capAapClient {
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

impl L2capAapClient {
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

    /// `stereo_mic` is the name for the headphones' microphone, if they can send it here.
    pub fn start(&mut self, mac: &str, requires_off_unlock: bool, stereo_mic: Option<String>) {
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
            mac,
            requires_off_unlock,
            stereo_mic,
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
        for pkt in self.heart.lock().unwrap().set(false, Ready::Yes, now_ts()) {
            self.send_raw(&pkt);
        }
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(fd) = self.link.lock().unwrap().take() {
            // Wakes the worker, which is blocked in recv().
            unsafe { libc::shutdown(fd.as_raw_fd(), libc::SHUT_RDWR) };
        }
        self.active_mac = None;
        {
            let mut st = self.state.lock().unwrap();
            if !std::mem::replace(&mut st.aap_connected, false) {
                return;
            }
            st.mic_in_use = false;
            st.heart = Default::default();
            st.sharing = Default::default();
        }
        self.report();
    }

    pub fn send_raw(&self, pkt: &[u8]) -> bool {
        let Some(fd) = self.link.lock().unwrap().clone() else {
            return false;
        };
        let ok = send_fd(fd.as_raw_fd(), pkt).is_ok();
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
            {
                let mut st = self.state.lock().unwrap();
                st.listening_mode = Some(mode);
            }
            self.report();
        }
        ok
    }

    pub fn cycle_listening_mode(&self, mask: u8) -> Option<u8> {
        let next = next_cycle_mode(&self.state(), mask)?;
        if self.set_listening_mode(next) {
            Some(next)
        } else {
            None
        }
    }

    /// What press and hold switches between. They want two at least.
    pub fn set_press_modes(&self, mask: u8) -> bool {
        self.send_control(CMD_LISTENING_MODE_CONFIGS, mask)
    }

    pub fn set_auto_anc_strength(&self, level: u8) -> bool {
        let v = level.min(100);
        let ok = self.send_control(CMD_AUTO_ANC_STRENGTH, v);
        if ok {
            {
                let mut st = self.state.lock().unwrap();
                st.auto_anc_strength = v;
            }
            self.report();
        }
        ok
    }

    pub fn set_chime_volume(&self, level: u8) -> bool {
        let v = level.min(100);
        let ok = self.send_control(CMD_CHIME_VOLUME, v);
        if ok {
            {
                let mut st = self.state.lock().unwrap();
                st.chime_volume = v;
            }
            self.report();
        }
        ok
    }

    pub fn set_conversation_detect(&self, enabled: bool) -> bool {
        let ok = self.send_control(CMD_CONVERSATION_DETECT, if enabled { 1 } else { 2 });
        if ok {
            {
                let mut st = self.state.lock().unwrap();
                st.conversation_detect = Some(enabled);
                if !enabled {
                    st.speaking_detected = false;
                }
            }
            self.report();
        }
        ok
    }

    pub fn set_adaptive_volume(&self, enabled: bool) -> bool {
        let ok = self.send_control(CMD_ADAPTIVE_VOLUME, if enabled { 1 } else { 2 });
        if ok {
            {
                let mut st = self.state.lock().unwrap();
                st.adaptive_volume = Some(enabled);
            }
            self.report();
        }
        ok
    }

    pub fn set_one_bud_anc(&self, enabled: bool) -> bool {
        let ok = self.send_control(CMD_ONE_BUD_ANC, if enabled { 1 } else { 2 });
        if ok {
            {
                let mut st = self.state.lock().unwrap();
                st.one_bud_anc = Some(enabled);
            }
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
            {
                let mut st = self.state.lock().unwrap();
                st.mic_mode = Some(mode);
            }
            self.report();
        }
        ok
    }

    pub fn set_crown_direction(&self, dir: CrownDirection) -> bool {
        let ok = self.send_control(CMD_CROWN_DIRECTION, dir as u8);
        if ok {
            {
                let mut st = self.state.lock().unwrap();
                st.crown_direction = Some(dir);
            }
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
            {
                let mut st = self.state.lock().unwrap();
                st.device_name = new_name.trim().to_string();
            }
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
}

impl Drop for L2capAapClient {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Session {
    mac: String,
    requires_off_unlock: bool,
    stereo_mic: Option<String>,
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
    /// What this computer plays. It outlives the connection.
    activity: Arc<Mutex<Activity>>,
    turns: Arc<Mutex<Turns>>,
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

    fn run(self) {
        while !self.stopped() {
            match connect_l2cap(&self.mac) {
                Ok(fd) => self.serve(Arc::new(fd)),
                Err(err) => self.update(|st| {
                    st.aap_connected = false;
                    st.last_error = err.to_string();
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

    fn serve(&self, fd: Arc<OwnedFd>) {
        {
            let activity = self.activity.lock().unwrap();
            let own = own_address(fd.as_raw_fd()).unwrap_or_default();
            *self.turns.lock().unwrap() = Turns::new(own, *activity);
        }
        *self.link.lock().unwrap() = Some(fd.clone());
        self.update(|st| {
            st.aap_connected = true;
            st.last_error.clear();
            st.last_update_ts = now_ts();
        });

        for (pkt, delay_ms) in init_sequence(self.requires_off_unlock) {
            if self.stopped() {
                break;
            }
            if send_fd(fd.as_raw_fd(), &pkt).is_ok() {
                self.log.push("TX", &pkt);
            }
            thread::sleep(Duration::from_millis(delay_ms));
        }

        let mic = self.stereo_mic.as_deref().and_then(|name| {
            let (fd, log) = (fd.clone(), self.log.clone());
            let send = move |pkt: &[u8]| {
                if send_fd(fd.as_raw_fd(), pkt).is_ok() {
                    log.push("TX", pkt);
                }
            };
            let (stop, state) = (self.stop.clone(), self.state.clone());
            let (on_change, order) = (self.on_change.clone(), self.order.clone());
            let on_use = move |in_use: bool| {
                {
                    let mut st = state.lock().unwrap();
                    if stop.load(Ordering::Relaxed) || !st.aap_connected {
                        return;
                    }
                    st.mic_in_use = in_use;
                }
                report(&order, &state, &on_change, || stop.load(Ordering::Relaxed));
            };
            StereoMic::start(&self.mac, name, send, on_use)
        });

        let mut buf = [0u8; AAP_ROOM as usize];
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
            self.beat(&fd, None);
            if !subscribed && attempts < SUBSCRIBE_ATTEMPTS && asked.elapsed() > SUBSCRIBE_WAIT {
                if send_fd(fd.as_raw_fd(), &PKT_REQUEST_NOTIFICATIONS).is_ok() {
                    self.log.push("TX", &PKT_REQUEST_NOTIFICATIONS);
                }
                asked = Instant::now();
                attempts += 1;
            }
            if subscribed
                && !has_keys
                && key_attempts < KEY_ATTEMPTS
                && (key_attempts == 0 || asked.elapsed() > SUBSCRIBE_WAIT)
            {
                if send_fd(fd.as_raw_fd(), &proximity::PKT_REQUEST_KEYS).is_ok() {
                    self.log.push("TX", &proximity::PKT_REQUEST_KEYS);
                }
                asked = Instant::now();
                key_attempts += 1;
            }
            let n = unsafe { libc::recv(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), 0) };
            if n > 0 {
                let pkt = &buf[..n as usize];
                if let Some(keys) = ProximityKeys::parse(pkt) {
                    has_keys = true;
                    if !self.stopped() {
                        (self.on_keys)(&self.mac, keys);
                    }
                }
                subscribed |= aap::is_battery(pkt);
                // What the microphone hears never reaches the log or the state.
                if mic.as_ref().is_some_and(|m| m.feed(pkt)) {
                    continue;
                }
                // Both look at the list of sensors.
                let followed = self.follow(&fd, pkt, &mut last_imu);
                if !self.beat(&fd, Some(pkt)) && !followed {
                    self.on_packet(pkt);
                    self.take_turns(&fd, pkt);
                }
                continue;
            }
            if n == 0 {
                break;
            }
            let err = io::Error::last_os_error();
            if !matches!(
                err.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
            ) {
                error = err.to_string();
                break;
            }
        }

        *self.link.lock().unwrap() = None;
        self.update(|st| {
            st.aap_connected = false;
            st.last_error = error;
            // The headphones forget the stream when the link drops.
            st.imu.enabled = false;
            st.heart = Default::default();
            st.sharing = Default::default();
            st.mic_in_use = false;
        });
    }

    /// Moves the heart rate along, with a packet or without. True if the packet was only that.
    fn beat(&self, fd: &OwnedFd, pkt: Option<&[u8]>) -> bool {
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
            if send_fd(fd.as_raw_fd(), &pkt).is_ok() {
                self.log.push("TX", &pkt);
            }
        }
        if self.state.lock().unwrap().heart != view {
            self.update(|st| st.heart = view);
        }
        mine
    }

    /// Agrees with the other devices on who has the headphones.
    fn take_turns(&self, fd: &OwnedFd, pkt: &[u8]) {
        let (send, view) = {
            let mut turns = self.turns.lock().unwrap();
            (turns.packet(pkt), turns.view().clone())
        };
        for pkt in send {
            if send_fd(fd.as_raw_fd(), &pkt).is_ok() {
                self.log.push("TX", &pkt);
            }
        }
        if self.state.lock().unwrap().sharing != view {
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
    fn follow(&self, fd: &OwnedFd, pkt: &[u8], shown: &mut Option<Instant>) -> bool {
        let (moved, missing) = {
            let mut motion = self.motion.lock().unwrap();
            (motion.packet(pkt), motion.is_missing())
        };
        let Some(moved) = moved else { return false };
        for pkt in moved.send {
            if send_fd(fd.as_raw_fd(), &pkt).is_ok() {
                self.log.push("TX", &pkt);
            }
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
impl L2capAapClient {
    /// Runs a real session over a socket pair, with the test on the other end.
    pub(crate) fn start_over_socketpair(&mut self, mac: &str) -> OwnedFd {
        self.stop();
        let mut fds = [0; 2];
        let rc = unsafe {
            libc::socketpair(libc::AF_UNIX, libc::SOCK_SEQPACKET, 0, fds.as_mut_ptr())
        };
        assert_eq!(rc, 0);
        let (ours, theirs) =
            unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        set_socket_timeout(ours.as_raw_fd(), 1);
        self.active_mac = Some(mac.into());
        self.stop_flag = Arc::default();
        self.state = Arc::default();
        self.link = Arc::default();
        self.heart = Arc::default();
        self.motion = Arc::default();
        self.turns = Arc::default();
        let session = Session {
            mac: mac.into(),
            requires_off_unlock: false,
            stereo_mic: None,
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
        let ours = Arc::new(ours);
        *self.link.lock().unwrap() = Some(ours.clone());
        thread::spawn(move || session.serve(ours));
        theirs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Close PodStudio, put them on and give their address in `PS_MAC`. It never
    /// writes a reading.
    #[test]
    #[ignore = "needs headphones with the sensor, in your ears"]
    fn measures_with_real_headphones() {
        let mac = std::env::var("PS_MAC").expect("PS_MAC");
        let mut client = L2capAapClient::new(Arc::new(|_| {}), Arc::new(|_, _| {}), PacketLog::default());
        client.start(&mac, false, None);
        let start = Instant::now();
        let wait = |what: &str, secs: u64, ready: &dyn Fn(&AAPState) -> bool| {
            let since = Instant::now();
            while !ready(&client.state()) {
                let status = client.state().heart.status;
                assert!(since.elapsed() < Duration::from_secs(secs), "{what}: {status:?}");
                thread::sleep(Duration::from_millis(50));
            }
            eprintln!("{:5.1} s  {what}", start.elapsed().as_secs_f32());
        };
        wait("worn", 10, &|st| st.in_ear_count() > 0);
        for _ in 0..2 {
            assert!(client.set_heart_rate(true));
            wait("live", 25, &|st| st.heart.status == heart::HeartStatus::Live);
            thread::sleep(Duration::from_secs(5));
            assert!(client.state().heart.bpm.is_some());
            assert!(client.set_heart_rate(false));
            thread::sleep(Duration::from_secs(1));
            assert!(!client.state().imu.enabled, "taken for head tracking");
        }
        client.stop();
    }

    #[test]
    fn takes_messages_long_enough_for_the_heart_rate_sensor() {
        assert_eq!(std::mem::size_of::<L2capOptions>(), 12);
        let fd = unsafe { libc::socket(libc::AF_BLUETOOTH, libc::SOCK_SEQPACKET, 0) };
        if fd < 0 {
            return; // No Bluetooth in this kernel.
        }
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        set_room(fd.as_raw_fd(), AAP_ROOM).unwrap();
        let mut options = L2capOptions::default();
        let mut len = 12;
        let at = (&mut options as *mut L2capOptions).cast::<libc::c_void>();
        assert_eq!(unsafe { libc::getsockopt(fd.as_raw_fd(), 6, 1, at, &mut len) }, 0);
        assert_eq!(options.imtu, AAP_ROOM);
    }

    /// Subscriptions received by headphones that answer the `answer_at`th one, or never.
    fn subscriptions(answer_at: usize, wait: Duration) -> usize {
        let mut client = L2capAapClient::new(Arc::new(|_| {}), Arc::new(|_, _| {}), PacketLog::default());
        let peer = client.start_over_socketpair("AA:BB:CC:DD:EE:FF");
        set_socket_timeout(peer.as_raw_fd(), 1);
        let start = Instant::now();
        let mut count = 0;
        let mut buf = [0u8; 256];
        while start.elapsed() < wait {
            let n = unsafe { libc::recv(peer.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), 0) };
            if n > 0 && buf[..n as usize] == PKT_REQUEST_NOTIFICATIONS {
                count += 1;
                if count == answer_at {
                    let battery = [4, 0, 4, 0, 4, 0, 1, 2, 1, 90, 2, 1];
                    send_fd(peer.as_raw_fd(), &battery).unwrap();
                }
            }
        }
        count
    }

    #[test]
    fn asks_again_until_the_headphones_answer() {
        let ignored = thread::spawn(|| subscriptions(0, Duration::from_secs(7)));
        let answered = thread::spawn(|| subscriptions(1, Duration::from_secs(7)));
        assert!(ignored.join().unwrap() >= 3);
        assert_eq!(answered.join().unwrap(), 1);
    }

    #[test]
    fn takes_and_hands_over_shared_headphones() {
        let (tx, rx) = std::sync::mpsc::channel();
        let on_change = Arc::new(move |st: AAPState| {
            let _ = tx.send(st);
        });
        let mut client = L2capAapClient::new(on_change, Arc::new(|_, _| {}), PacketLog::default());
        let peer = client.start_over_socketpair("AA:BB:CC:DD:EE:FF");
        set_socket_timeout(peer.as_raw_fd(), 3);
        let say = |body: &[u8]| {
            let mut pkt = vec![4, 0, 4, 0];
            pkt.extend(body);
            send_fd(peer.as_raw_fd(), &pkt).unwrap();
        };
        let owns = |value: u8| loop {
            let mut buf = [0u8; 256];
            let n = unsafe { libc::recv(peer.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), 0) };
            assert!(n > 0, "never said {value}");
            if buf[4..8] == [9, 0, 6, value] {
                return;
            }
        };
        let wait = |ready: &dyn Fn(&AAPState) -> bool| loop {
            if ready(&rx.recv_timeout(Duration::from_secs(3)).expect("a state")) {
                return;
            }
        };
        say(&[0x2E, 0, 1, 0, 1, 0xBB, 0, 0, 0, 0, 2, 2, 1]);
        say(&[0x0E, 0, 2, 0, 0, 0, 0, 0xBB, 2]);
        wait(&|st| st.sharing.others == 1 && st.sharing.busy);
        client.set_activity(Activity::MEDIA);
        owns(1);
        say(&[9, 0, 6, 1, 0, 0, 0]);
        let mut wanted = vec![0x11, 0, 2, 0, 0, 0, 0, 0xBB, 33, 0, 1, 0xE1, 0x5F];
        wanted.extend(b"audioRoutingSetOwnershipToFalse");
        wanted.push(1);
        say(&wanted);
        owns(0);
        wait(&|st| st.sharing.lost == 1);
    }

    #[test]
    fn measures_the_heart_rate_and_stops_when_it_leaves() {
        let (tx, rx) = std::sync::mpsc::channel();
        let on_change = Arc::new(move |st: AAPState| {
            let _ = tx.send(st);
        });
        let log = PacketLog::default();
        let mut client = L2capAapClient::new(on_change, Arc::new(|_, _| {}), log.clone());
        assert!(!client.set_heart_rate(true), "nothing to measure with");
        let peer = client.start_over_socketpair("AA:BB:CC:DD:EE:FF");
        set_socket_timeout(peer.as_raw_fd(), 3);
        // The next sensor command the headphones get.
        let command = || loop {
            let mut buf = [0u8; 256];
            let n = unsafe { libc::recv(peer.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), 0) };
            assert!(n > 0, "no command");
            if buf[4] == 0x17 {
                return buf[12..n as usize].to_vec();
            }
        };
        let sensors = |body: &[u8]| {
            let mut pkt = vec![4, 0, 4, 0, 0x17, 0, 0, 0, 0x10, 0, body.len() as u8, 0];
            pkt.extend(body);
            send_fd(peer.as_raw_fd(), &pkt).unwrap();
        };
        let wait = |ready: &dyn Fn(&AAPState) -> bool| loop {
            let st = rx.recv_timeout(Duration::from_secs(3)).expect("a state");
            if ready(&st) {
                return st;
            }
        };

        send_fd(peer.as_raw_fd(), &[4, 0, 4, 0, 6, 0, 0, 0]).unwrap();
        wait(&|st| st.in_ear_count() == 2);
        assert!(client.set_heart_rate(true));
        assert_eq!(command(), [0x22, 0]);
        let mut list = vec![0x2A, 20, 8, 20, 0x12, 16];
        list.extend(b"HeartRateService");
        sensors(&list);
        assert_eq!(command()[13..], 1_000_000u32.to_le_bytes());
        let mut reading = vec![0x3A, 22, 8, 20, 0x1A, 18, 1, 72, 0xA5];
        reading.extend([0; 15]);
        sensors(&reading);
        assert_eq!(wait(&|st| st.heart.bpm.is_some()).heart.bpm, Some(72));
        assert!(log.last(50).iter().all(|line| !line.starts_with("RX 04 00 04 00 17")));

        client.stop();
        assert_eq!(command()[13..], [0; 4], "told to stop measuring");
        assert_eq!(client.state().heart, Default::default());
    }

    #[test]
    fn receives_the_keys_without_logging_them() {
        use podstudio_core::proximity::testing;
        let (tx, rx) = std::sync::mpsc::channel();
        let log = PacketLog::default();
        let on_keys = Arc::new(move |mac: &str, keys| {
            let _ = tx.send((mac.to_string(), keys));
        });
        let mut client = L2capAapClient::new(Arc::new(|_| {}), on_keys, log.clone());
        let peer = client.start_over_socketpair("AA:BB:CC:DD:EE:FF");
        set_socket_timeout(peer.as_raw_fd(), 1);
        send_fd(peer.as_raw_fd(), &[4, 0, 4, 0, 4, 0, 1, 2, 1, 90, 2, 1]).unwrap();

        let start = Instant::now();
        let mut buf = [0u8; 256];
        while start.elapsed() < Duration::from_secs(5) {
            let n = unsafe { libc::recv(peer.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), 0) };
            if n > 0 && buf[..n as usize] == proximity::PKT_REQUEST_KEYS {
                send_fd(peer.as_raw_fd(), &testing::reply()).unwrap();
                break;
            }
        }
        let (mac, keys) = rx.recv_timeout(Duration::from_secs(3)).expect("keys");
        assert_eq!((mac.as_str(), keys), ("AA:BB:CC:DD:EE:FF", testing::keys()));
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(log.last(1), ["RX 04 00 04 00 31 00"]);
    }
}
