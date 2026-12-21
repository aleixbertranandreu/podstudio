//! Native Linux `AF_BLUETOOTH` / `BTPROTO_L2CAP` (`PSM 0x1001`) AAP transport.

use podstudio_core::aap::{
    self, build_chime_trigger_packet, build_control_packet, build_custom_transparency_packet,
    build_rename_packet, hex_string, init_sequence, next_cycle_mode, AAP_PSM,
    CMD_ADAPTIVE_VOLUME, CMD_ALLOW_OFF_MODE, CMD_AUTO_ANC_STRENGTH, CMD_CHIME_VOLUME,
    CMD_CONVERSATION_DETECT, CMD_CROWN_DIRECTION, CMD_HEAD_GESTURES, CMD_LISTENING_MODE,
    CMD_LISTENING_MODE_CONFIGS, CMD_LOUD_SOUND_REDUCTION, CMD_MIC_MODE, CMD_ONE_BUD_ANC,
    CMD_STEM_HOLD_LEFT, CMD_STEM_HOLD_RIGHT, PKT_HEAD_TRACKING_START, PKT_HEAD_TRACKING_STOP,
};
use podstudio_core::{
    AAPState, CrownDirection, CustomTransparencyConfig, OpenTrackBridge, StemAction, MODE_ADAPTIVE,
    MODE_ANC, MODE_OFF, MODE_TRANSPARENCY,
};
use std::collections::VecDeque;
use std::io;
use std::os::unix::io::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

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

fn connect_l2cap(mac: &str) -> io::Result<OwnedFd> {
    let bdaddr = parse_bdaddr(mac)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid Bluetooth MAC"))?;
    let raw_fd = unsafe { libc::socket(libc::AF_BLUETOOTH, libc::SOCK_SEQPACKET, 0) };
    if raw_fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };
    set_socket_timeout(fd.as_raw_fd(), 4);

    let addr = SockAddrL2 {
        l2_family: libc::AF_BLUETOOTH as libc::sa_family_t,
        l2_psm: AAP_PSM.to_le(),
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

fn send_fd(fd: libc::c_int, data: &[u8]) -> io::Result<()> {
    let n = unsafe { libc::send(fd, data.as_ptr().cast(), data.len(), 0) };
    if n < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

pub struct L2capAapClient {
    state: Arc<Mutex<AAPState>>,
    packet_log: Arc<Mutex<VecDeque<String>>>,
    tx_fd: Arc<Mutex<Option<libc::c_int>>>,
    opentrack: Arc<Mutex<Option<OpenTrackBridge>>>,
    active_mac: Option<String>,
    stop_flag: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    on_change: Arc<dyn Fn(AAPState) + Send + Sync>,
}

impl L2capAapClient {
    pub fn new(on_change: Arc<dyn Fn(AAPState) + Send + Sync>) -> Self {
        Self {
            state: Arc::new(Mutex::new(AAPState::default())),
            packet_log: Arc::new(Mutex::new(VecDeque::with_capacity(60))),
            tx_fd: Arc::new(Mutex::new(None)),
            opentrack: Arc::new(Mutex::new(OpenTrackBridge::new("127.0.0.1:4242").ok())),
            active_mac: None,
            stop_flag: Arc::new(AtomicBool::new(true)),
            handle: None,
            on_change,
        }
    }

    pub fn mac(&self) -> Option<&str> {
        self.active_mac.as_deref()
    }

    pub fn state(&self) -> AAPState {
        self.state.lock().unwrap().clone()
    }

    pub fn packet_log(&self) -> Vec<String> {
        self.packet_log.lock().unwrap().iter().cloned().collect()
    }

    pub fn start(&mut self, mac: &str, requires_off_unlock: bool) {
        self.stop();
        let mac_up = mac.to_ascii_uppercase();
        self.active_mac = Some(mac_up.clone());
        let stop = Arc::new(AtomicBool::new(false));
        self.stop_flag = stop.clone();

        *self.state.lock().unwrap() = AAPState::default();
        self.packet_log.lock().unwrap().clear();

        let state = self.state.clone();
        let log = self.packet_log.clone();
        let tx_fd = self.tx_fd.clone();
        let opentrack = self.opentrack.clone();
        let on_change = self.on_change.clone();

        let handle = thread::spawn(move || {
            let push_log = |dir: &str, bytes: &[u8]| {
                let mut q = log.lock().unwrap();
                if q.len() >= 60 {
                    q.pop_front();
                }
                q.push_back(format!("{dir} {}", hex_string(bytes)));
            };

            while !stop.load(Ordering::Relaxed) {
                match connect_l2cap(&mac_up) {
                    Ok(owned) => {
                        let fd = owned.as_raw_fd();
                        *tx_fd.lock().unwrap() = Some(fd);
                        {
                            let mut st = state.lock().unwrap();
                            st.aap_connected = true;
                            st.last_error.clear();
                            st.last_update_ts = now_ts();
                        }
                        on_change(state.lock().unwrap().clone());

                        for (pkt, delay_ms) in init_sequence(requires_off_unlock) {
                            if stop.load(Ordering::Relaxed) {
                                break;
                            }
                            if send_fd(fd, &pkt).is_ok() {
                                push_log("TX", &pkt);
                            }
                            thread::sleep(Duration::from_millis(delay_ms));
                        }

                        let mut buf = [0u8; 2048];
                        while !stop.load(Ordering::Relaxed) {
                            let n =
                                unsafe { libc::recv(fd, buf.as_mut_ptr().cast(), buf.len(), 0) };
                            if n > 0 {
                                let pkt = &buf[..n as usize];
                                // Avoid flooding diagnostic log with 100Hz IMU frames
                                let is_imu = pkt.len() >= 6
                                    && pkt[4] == (aap::OP_HEAD_TRACKING & 0xFF) as u8
                                    && pkt[5] == 0x00;
                                if !is_imu {
                                    push_log("RX", pkt);
                                }
                                let (changed, imu_snap) = {
                                    let mut st = state.lock().unwrap();
                                    let ch = aap::apply_packet(&mut st, pkt, now_ts());
                                    (ch, if is_imu { Some(st.imu.clone()) } else { None })
                                };
                                if let Some(imu) = imu_snap {
                                    if let Ok(guard) = opentrack.lock() {
                                        if let Some(ref bridge) = *guard {
                                            let _ = bridge.send_imu(&imu);
                                        }
                                    }
                                }
                                if changed {
                                    on_change(state.lock().unwrap().clone());
                                }
                            } else if n == 0 {
                                break;
                            } else {
                                let err = io::Error::last_os_error();
                                if err.kind() == io::ErrorKind::WouldBlock
                                    || err.kind() == io::ErrorKind::TimedOut
                                    || err.kind() == io::ErrorKind::Interrupted
                                {
                                    continue;
                                }
                                state.lock().unwrap().last_error = err.to_string();
                                break;
                            }
                        }

                        *tx_fd.lock().unwrap() = None;
                        drop(owned);
                        state.lock().unwrap().aap_connected = false;
                        on_change(state.lock().unwrap().clone());
                    }
                    Err(err) => {
                        {
                            let mut st = state.lock().unwrap();
                            st.aap_connected = false;
                            st.last_error = err.to_string();
                        }
                        on_change(state.lock().unwrap().clone());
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
        self.handle = Some(handle);
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(fd) = self.tx_fd.lock().unwrap().take() {
            unsafe {
                libc::shutdown(fd, libc::SHUT_RDWR);
            }
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        self.active_mac = None;
        let mut st = self.state.lock().unwrap();
        let was = st.aap_connected;
        st.aap_connected = false;
        let snap = st.clone();
        drop(st);
        if was {
            (self.on_change)(snap);
        }
    }

    pub fn send_raw(&self, pkt: &[u8]) -> bool {
        let Some(fd) = *self.tx_fd.lock().unwrap() else {
            return false;
        };
        let ok = send_fd(fd, pkt).is_ok();
        if ok {
            let mut q = self.packet_log.lock().unwrap();
            if q.len() >= 60 {
                q.pop_front();
            }
            q.push_back(format!("TX {}", hex_string(pkt)));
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
            let snap = {
                let mut st = self.state.lock().unwrap();
                st.listening_mode = Some(mode);
                st.clone()
            };
            (self.on_change)(snap);
        }
        ok
    }

    pub fn cycle_listening_mode(&self) -> Option<u8> {
        let next = next_cycle_mode(&self.state())?;
        if self.set_listening_mode(next) {
            Some(next)
        } else {
            None
        }
    }

    pub fn set_listening_mode_configs(&self, mask: u8) -> bool {
        let clean = mask & 0x0F;
        if clean == 0 {
            return false;
        }
        let ok = self.send_control(CMD_LISTENING_MODE_CONFIGS, clean);
        if ok {
            let snap = {
                let mut st = self.state.lock().unwrap();
                st.listening_mode_configs = clean;
                st.clone()
            };
            (self.on_change)(snap);
        }
        ok
    }

    pub fn set_auto_anc_strength(&self, level: u8) -> bool {
        let v = level.min(100);
        let ok = self.send_control(CMD_AUTO_ANC_STRENGTH, v);
        if ok {
            let snap = {
                let mut st = self.state.lock().unwrap();
                st.auto_anc_strength = v;
                st.clone()
            };
            (self.on_change)(snap);
        }
        ok
    }

    pub fn set_chime_volume(&self, level: u8) -> bool {
        let v = level.min(100);
        let ok = self.send_control(CMD_CHIME_VOLUME, v);
        if ok {
            let snap = {
                let mut st = self.state.lock().unwrap();
                st.chime_volume = v;
                st.clone()
            };
            (self.on_change)(snap);
        }
        ok
    }

    pub fn set_conversation_detect(&self, enabled: bool) -> bool {
        let ok = self.send_control(CMD_CONVERSATION_DETECT, if enabled { 1 } else { 2 });
        if ok {
            let snap = {
                let mut st = self.state.lock().unwrap();
                st.conversation_detect = Some(enabled);
                if !enabled {
                    st.speaking_detected = false;
                }
                st.clone()
            };
            (self.on_change)(snap);
        }
        ok
    }

    pub fn set_adaptive_volume(&self, enabled: bool) -> bool {
        let ok = self.send_control(CMD_ADAPTIVE_VOLUME, if enabled { 1 } else { 2 });
        if ok {
            let snap = {
                let mut st = self.state.lock().unwrap();
                st.adaptive_volume = Some(enabled);
                st.clone()
            };
            (self.on_change)(snap);
        }
        ok
    }

    pub fn set_one_bud_anc(&self, enabled: bool) -> bool {
        let ok = self.send_control(CMD_ONE_BUD_ANC, if enabled { 1 } else { 2 });
        if ok {
            let snap = {
                let mut st = self.state.lock().unwrap();
                st.one_bud_anc = Some(enabled);
                st.clone()
            };
            (self.on_change)(snap);
        }
        ok
    }

    pub fn set_loud_sound_reduction(&self, enabled: bool) -> bool {
        let ok = self.send_control(CMD_LOUD_SOUND_REDUCTION, if enabled { 1 } else { 2 });
        if ok {
            let snap = {
                let mut st = self.state.lock().unwrap();
                st.loud_sound_reduction = Some(enabled);
                st.clone()
            };
            (self.on_change)(snap);
        }
        ok
    }

    pub fn set_head_gestures(&self, enabled: bool) -> bool {
        let ok = self.send_control(CMD_HEAD_GESTURES, if enabled { 1 } else { 2 });
        if ok {
            let snap = {
                let mut st = self.state.lock().unwrap();
                st.head_gestures = Some(enabled);
                st.clone()
            };
            (self.on_change)(snap);
        }
        ok
    }

    pub fn set_mic_mode(&self, mode: u8) -> bool {
        if mode > 2 {
            return false;
        }
        let ok = self.send_control(CMD_MIC_MODE, mode);
        if ok {
            let snap = {
                let mut st = self.state.lock().unwrap();
                st.mic_mode = Some(mode);
                st.clone()
            };
            (self.on_change)(snap);
        }
        ok
    }

    pub fn set_stem_action(&self, side: &str, action: StemAction) -> bool {
        let ident = if side.eq_ignore_ascii_case("right") || side.eq_ignore_ascii_case("r") {
            CMD_STEM_HOLD_RIGHT
        } else {
            CMD_STEM_HOLD_LEFT
        };
        let ok = self.send_control(ident, action.to_raw());
        if ok {
            let snap = {
                let mut st = self.state.lock().unwrap();
                if ident == CMD_STEM_HOLD_RIGHT {
                    st.stem_right = action;
                } else {
                    st.stem_left = action;
                }
                st.clone()
            };
            (self.on_change)(snap);
        }
        ok
    }

    pub fn set_crown_direction(&self, dir: CrownDirection) -> bool {
        let ok = self.send_control(CMD_CROWN_DIRECTION, dir.to_raw());
        if ok {
            let snap = {
                let mut st = self.state.lock().unwrap();
                st.crown_direction = dir;
                st.clone()
            };
            (self.on_change)(snap);
        }
        ok
    }

    pub fn rename_device(&self, new_name: &str) -> bool {
        let Some(pkt) = build_rename_packet(new_name) else {
            return false;
        };
        let ok = self.send_raw(&pkt);
        if ok {
            let snap = {
                let mut st = self.state.lock().unwrap();
                st.device_name = new_name.trim().to_string();
                st.clone()
            };
            (self.on_change)(snap);
        }
        ok
    }

    pub fn set_head_tracking(&self, enabled: bool) -> bool {
        let pkt: &[u8] = if enabled {
            &PKT_HEAD_TRACKING_START
        } else {
            &PKT_HEAD_TRACKING_STOP
        };
        let ok = self.send_raw(pkt);
        if ok {
            let snap = {
                let mut st = self.state.lock().unwrap();
                st.imu.enabled = enabled;
                st.clone()
            };
            (self.on_change)(snap);
        }
        ok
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
        let snap = {
            let mut st = self.state.lock().unwrap();
            st.imu.opentrack_enabled = enabled;
            if let Some(t) = target {
                st.imu.opentrack_target = t.to_string();
            }
            st.clone()
        };
        (self.on_change)(snap);
        true
    }

    pub fn set_custom_transparency(&self, cfg: CustomTransparencyConfig) -> bool {
        let pkt = build_custom_transparency_packet(&cfg);
        let ok = self.send_raw(&pkt);
        if ok {
            let snap = {
                let mut st = self.state.lock().unwrap();
                st.custom_transparency = cfg;
                st.clone()
            };
            (self.on_change)(snap);
        }
        ok
    }

    pub fn play_find_my_chime(&self, side: &str) -> bool {
        let pkt = build_chime_trigger_packet(side);
        self.send_raw(&pkt)
    }
}

impl Drop for L2capAapClient {
    fn drop(&mut self) {
        self.stop();
    }
}
