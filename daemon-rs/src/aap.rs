use crate::models::{
    AAPState, BatteryInfo, MODE_ADAPTIVE, MODE_ANC, MODE_OFF, MODE_TRANSPARENCY,
};
use std::collections::VecDeque;
use std::io;
use std::os::unix::io::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const AAP_PSM: u16 = 0x1001;
pub const HEADER: [u8; 4] = [0x04, 0x00, 0x04, 0x00];

pub const PKT_HANDSHAKE: [u8; 16] = [
    0x00, 0x00, 0x04, 0x00, 0x01, 0x00, 0x02, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];
pub const PKT_SET_FEATURES: [u8; 14] = [
    0x04, 0x00, 0x04, 0x00, 0x4D, 0x00, 0xFF, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];
pub const PKT_REQUEST_NOTIFICATIONS: [u8; 10] = [
    0x04, 0x00, 0x04, 0x00, 0x0F, 0x00, 0xFF, 0xFF, 0xFF, 0xFF,
];

const OP_BATTERY: u16 = 0x0004;
const OP_EAR_DETECTION: u16 = 0x0006;
const OP_CONTROL: u16 = 0x0009;
const OP_METADATA: u16 = 0x001D;
const OP_CONVERSATION_ALERT: u16 = 0x004B;

pub const CMD_MIC_MODE: u8 = 0x01;
pub const CMD_LISTENING_MODE: u8 = 0x0D;
pub const CMD_LISTENING_MODE_CONFIGS: u8 = 0x1A;
pub const CMD_ONE_BUD_ANC: u8 = 0x1B;
pub const CMD_CHIME_VOLUME: u8 = 0x1F;
pub const CMD_ADAPTIVE_VOLUME: u8 = 0x26;
pub const CMD_CONVERSATION_DETECT: u8 = 0x28;
pub const CMD_AUTO_ANC_STRENGTH: u8 = 0x2E;
pub const CMD_ALLOW_OFF_MODE: u8 = 0x34; // Unlocks "Off" listening mode on AirPods Pro 2/3 (iOS 18+)

const BAT_SINGLE: u8 = 0x01;
const BAT_RIGHT: u8 = 0x02;
const BAT_LEFT: u8 = 0x04;
const BAT_CASE: u8 = 0x08;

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
    // BlueZ kernel sockaddr_l2 expects reversed byte order
    for (i, part) in parts.iter().rev().enumerate() {
        addr[i] = u8::from_str_radix(part, 16).ok()?;
    }
    Some(addr)
}

pub fn build_control_packet(ident: u8, data1: u8) -> [u8; 11] {
    [
        HEADER[0], HEADER[1], HEADER[2], HEADER[3], 0x09, 0x00, ident, data1, 0x00, 0x00, 0x00,
    ]
}

fn hex_string(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 3);
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn parse_metadata_strings(payload: &[u8]) -> Vec<String> {
    let mut result = Vec::new();
    for chunk in payload.split(|&b| b == 0) {
        if chunk.len() < 2 {
            continue;
        }
        let s = String::from_utf8_lossy(chunk);
        let cleaned: String = s
            .chars()
            .filter(|c| c.is_alphanumeric() || " -_'’./()".contains(*c))
            .collect();
        let trimmed = cleaned.trim();
        if trimmed.len() >= 2 && trimmed.chars().any(|c| c.is_alphanumeric()) {
            result.push(trimmed.to_string());
        }
    }
    result
}

pub fn apply_packet(state: &mut AAPState, data: &[u8]) -> bool {
    if data.len() < 6 || data[0..4] != HEADER {
        return false;
    }
    let opcode = (data[4] as u16) | ((data[5] as u16) << 8);
    state.last_update_ts = now_ts();
    let mut updated = false;

    match opcode {
        OP_BATTERY if data.len() >= 7 => {
            let count = data[6] as usize;
            let mut off = 7usize;
            for _ in 0..count {
                if off + 4 > data.len() {
                    break;
                }
                let comp = data[off];
                let level = data[off + 2];
                let status = data[off + 3];
                off += 5;
                let info = BatteryInfo::from_raw(level, status);
                match comp {
                    BAT_LEFT => {
                        state.left = info;
                        updated = true;
                    }
                    BAT_RIGHT => {
                        state.right = info;
                        updated = true;
                    }
                    BAT_CASE => {
                        state.case = info;
                        updated = true;
                    }
                    BAT_SINGLE => {
                        state.left = info.clone();
                        state.right = info;
                        updated = true;
                    }
                    _ => {}
                }
            }
        }
        OP_EAR_DETECTION if data.len() >= 8 => {
            state.primary_ear = data[6];
            state.secondary_ear = data[7];
            state.ear_data_received = true;
            updated = true;
        }
        OP_CONTROL if data.len() >= 8 => {
            let ident = data[6];
            let val = data[7];
            match ident {
                CMD_LISTENING_MODE
                    if matches!(val, MODE_OFF | MODE_ANC | MODE_TRANSPARENCY | MODE_ADAPTIVE) =>
                {
                    state.listening_mode = Some(val);
                    updated = true;
                }
                CMD_LISTENING_MODE_CONFIGS => {
                    state.listening_mode_configs = val & 0x0F;
                    updated = true;
                }
                CMD_AUTO_ANC_STRENGTH if val <= 100 => {
                    state.auto_anc_strength = val;
                    updated = true;
                }
                CMD_CHIME_VOLUME if val <= 100 => {
                    state.chime_volume = val;
                    updated = true;
                }
                CMD_CONVERSATION_DETECT if val == 1 || val == 2 => {
                    let on = val == 1;
                    state.conversation_detect = Some(on);
                    if !on {
                        state.speaking_detected = false;
                    }
                    updated = true;
                }
                CMD_ADAPTIVE_VOLUME if val == 1 || val == 2 => {
                    state.adaptive_volume = Some(val == 1);
                    updated = true;
                }
                CMD_ONE_BUD_ANC if val == 1 || val == 2 => {
                    state.one_bud_anc = Some(val == 1);
                    updated = true;
                }
                CMD_MIC_MODE if val <= 2 => {
                    state.mic_mode = Some(val);
                    updated = true;
                }
                _ => {}
            }
        }
        OP_METADATA if data.len() > 10 => {
            for s in parse_metadata_strings(&data[6..]) {
                if s.starts_with('A') && s.len() == 5 && s[1..].chars().all(|c| c.is_ascii_digit())
                {
                    state.model_number = s;
                    updated = true;
                } else if s.contains('.')
                    && s.chars().next().is_some_and(|c| c.is_ascii_digit())
                    && s.chars().all(|c| c.is_ascii_digit() || c == '.')
                {
                    if (s != "1.0.0" && s.len() <= 24) || state.firmware.is_empty() {
                        state.firmware = s;
                        updated = true;
                    }
                } else if (10..=12).contains(&s.len())
                    && s.chars()
                        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
                    && state.serial.is_empty()
                {
                    state.serial = s;
                    updated = true;
                } else if (s.contains("AirPods") || s.contains("Beats"))
                    && state.device_name.is_empty()
                {
                    state.device_name = s;
                    updated = true;
                }
            }
        }
        OP_CONVERSATION_ALERT if data.len() >= 10 => {
            // 04 00 04 00 4B 00 02 00 01 [level]; level 1/2=speaking, 3=stopped
            if state.conversation_detect == Some(false) {
                state.speaking_detected = false;
            } else if data[6] == 0x02 && data[8] == 0x01 {
                let level = data[9];
                state.speaking_detected = level == 0x01 || level == 0x02;
            }
            updated = true;
        }
        _ => {}
    }

    updated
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
        l2_bdaddr_type: 0, // BDADDR_BREDR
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

pub struct AAPClient {
    state: Arc<Mutex<AAPState>>,
    packet_log: Arc<Mutex<VecDeque<String>>>,
    tx_fd: Arc<Mutex<Option<libc::c_int>>>,
    active_mac: Option<String>,
    stop_flag: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    on_change: Arc<dyn Fn(AAPState) + Send + Sync>,
}

impl AAPClient {
    pub fn new(on_change: Arc<dyn Fn(AAPState) + Send + Sync>) -> Self {
        Self {
            state: Arc::new(Mutex::new(AAPState::default())),
            packet_log: Arc::new(Mutex::new(VecDeque::with_capacity(40))),
            tx_fd: Arc::new(Mutex::new(None)),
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

    pub fn start(&mut self, mac: &str) {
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
        let on_change = self.on_change.clone();

        let handle = thread::spawn(move || {
            let push_log = |dir: &str, bytes: &[u8]| {
                let mut q = log.lock().unwrap();
                if q.len() >= 40 {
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

                        // Init handshake sequence + unlock Off listening mode on Pro 2/3
                        let pkt_allow_off = build_control_packet(CMD_ALLOW_OFF_MODE, 0x01);
                        for (pkt, delay_ms) in [
                            (&PKT_HANDSHAKE[..], 150u64),
                            (&PKT_SET_FEATURES[..], 150),
                            (&PKT_REQUEST_NOTIFICATIONS[..], 100),
                            (&pkt_allow_off[..], 80),
                        ] {
                            if stop.load(Ordering::Relaxed) {
                                break;
                            }
                            if send_fd(fd, pkt).is_ok() {
                                push_log("TX", pkt);
                            }
                            thread::sleep(Duration::from_millis(delay_ms));
                        }

                        let mut buf = [0u8; 2048];
                        while !stop.load(Ordering::Relaxed) {
                            let n = unsafe { libc::recv(fd, buf.as_mut_ptr().cast(), buf.len(), 0) };
                            if n > 0 {
                                let pkt = &buf[..n as usize];
                                push_log("RX", pkt);
                                let changed = {
                                    let mut st = state.lock().unwrap();
                                    apply_packet(&mut st, pkt)
                                };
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
                                let mut st = state.lock().unwrap();
                                st.last_error = err.to_string();
                                break;
                            }
                        }

                        *tx_fd.lock().unwrap() = None;
                        drop(owned);
                        {
                            let mut st = state.lock().unwrap();
                            st.aap_connected = false;
                        }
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

                // Wait 3s before retry, waking quickly if stop is set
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

    pub fn send_control(&self, ident: u8, data1: u8) -> bool {
        let pkt = build_control_packet(ident, data1);
        let fd_opt = *self.tx_fd.lock().unwrap();
        let Some(fd) = fd_opt else {
            return false;
        };
        let ok = send_fd(fd, &pkt).is_ok();
        if ok {
            let mut q = self.packet_log.lock().unwrap();
            if q.len() >= 40 {
                q.pop_front();
            }
            q.push_back(format!("TX {}", hex_string(&pkt)));
        }
        ok
    }

    pub fn set_listening_mode(&self, mode: u8) -> bool {
        if !matches!(mode, MODE_OFF | MODE_ANC | MODE_TRANSPARENCY | MODE_ADAPTIVE) {
            return false;
        }
        if mode == MODE_OFF {
            // Ensure AirPods Pro 2/3 allow Off mode before switching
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
        let st = self.state();
        if !st.aap_connected {
            return None;
        }
        let order = [
            (MODE_ANC, 0x02u8),
            (MODE_TRANSPARENCY, 0x04),
            (MODE_ADAPTIVE, 0x08),
            (MODE_OFF, 0x01),
        ];
        let mut enabled: Vec<u8> = order
            .iter()
            .filter(|(_, bit)| st.listening_mode_configs & bit != 0)
            .map(|(m, _)| *m)
            .collect();
        if enabled.is_empty() {
            enabled = vec![MODE_ANC, MODE_TRANSPARENCY];
        }
        let next = match st.listening_mode.and_then(|cur| enabled.iter().position(|&m| m == cur)) {
            Some(idx) => enabled[(idx + 1) % enabled.len()],
            None => enabled[0],
        };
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
}

impl Drop for AAPClient {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bdaddr_reversal() {
        let addr = parse_bdaddr("AA:BB:CC:DD:EE:FF").unwrap();
        assert_eq!(addr, [0xFF, 0xEE, 0xDD, 0xCC, 0xBB, 0xAA]);
    }

    #[test]
    fn test_battery_packet_closed_case() {
        let mut st = AAPState::default();
        let pkt = [
            0x04, 0x00, 0x04, 0x00, 0x04, 0x00, 0x03,
            0x04, 0x01, 0x5E, 0x02, 0x01, // L=94 discharging
            0x02, 0x01, 0x5F, 0x02, 0x01, // R=95 discharging
            0x08, 0x01, 0x00, 0x04, 0x01, // Case=0 disconnected
        ];
        assert!(apply_packet(&mut st, &pkt));
        assert_eq!(st.left.level, Some(94));
        assert_eq!(st.right.level, Some(95));
        assert!(!st.case.available);
        assert_eq!(st.case.level, None);
    }

    #[test]
    fn test_conversation_alert_no_false_positive() {
        let mut st = AAPState::default();
        let stop_pkt = [0x04, 0x00, 0x04, 0x00, 0x4B, 0x00, 0x02, 0x00, 0x01, 0x03];
        apply_packet(&mut st, &stop_pkt);
        assert!(!st.speaking_detected);

        // Even level=1 when conversation_detect is explicitly disabled
        apply_packet(&mut st, &[0x04, 0x00, 0x04, 0x00, 0x09, 0x00, 0x28, 0x02, 0, 0, 0]);
        let start_pkt = [0x04, 0x00, 0x04, 0x00, 0x4B, 0x00, 0x02, 0x00, 0x01, 0x01];
        apply_packet(&mut st, &start_pkt);
        assert!(!st.speaking_detected);

        // Real speech when enabled
        apply_packet(&mut st, &[0x04, 0x00, 0x04, 0x00, 0x09, 0x00, 0x28, 0x01, 0, 0, 0]);
        apply_packet(&mut st, &start_pkt);
        assert!(st.speaking_detected);
        apply_packet(&mut st, &stop_pkt);
        assert!(!st.speaking_detected);
    }

    #[test]
    fn test_metadata_prefers_real_firmware() {
        let mut st = AAPState::default();
        let mut pkt = vec![0x04, 0x00, 0x04, 0x00, 0x1D, 0x00, 0x02, 0xF0, 0x00, 0x04, 0x00];
        pkt.extend_from_slice(
            b"AirPods Pro\x00A3064\x00Apple Inc.\x00H00X0Y0ZAA\x0091.343104600400000.29\x001.0.0\x00",
        );
        assert!(apply_packet(&mut st, &pkt));
        assert_eq!(st.model_number, "A3064");
        assert_eq!(st.firmware, "91.343104600400000.29");
        assert_eq!(st.serial, "H00X0Y0ZAA");
    }

    #[test]
    fn test_in_ear_count_one_bud() {
        let mut st = AAPState::default();
        apply_packet(&mut st, &[0x04, 0x00, 0x04, 0x00, 0x06, 0x00, 0x00, 0x00]);
        assert_eq!(st.in_ear_count(), 2);
        apply_packet(&mut st, &[0x04, 0x00, 0x04, 0x00, 0x06, 0x00, 0x00, 0x01]);
        assert_eq!(st.in_ear_count(), 1);
    }

    #[test]
    fn test_allow_off_mode_packet() {
        let pkt = build_control_packet(CMD_ALLOW_OFF_MODE, 0x01);
        assert_eq!(
            pkt,
            [0x04, 0x00, 0x04, 0x00, 0x09, 0x00, 0x34, 0x01, 0x00, 0x00, 0x00]
        );
    }
}
