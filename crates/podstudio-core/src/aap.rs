//! Complete Apple Accessory Protocol (AAP / AACP) wire-level packet builder and parser.
//!
//! Operates over Bluetooth Classic L2CAP `PSM 0x1001` (Linux native `AF_BLUETOOTH` or
//! Windows KMDF `\\.\PodStudioAAP` bridge).

use crate::state::{
    AAPState, BatteryInfo, CrownDirection, CustomTransparencyConfig, StemAction, MODE_ADAPTIVE,
    MODE_ANC, MODE_OFF, MODE_TRANSPARENCY,
};

pub const AAP_PSM: u16 = 0x1001;
pub const AAP_HEADER: [u8; 4] = [0x04, 0x00, 0x04, 0x00];

/// Initial session handshake.
pub const PKT_HANDSHAKE: [u8; 16] = [
    0x00, 0x00, 0x04, 0x00, 0x01, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

/// Enable H1/H2 extended feature flags (Adaptive Audio, Conversation Awareness, Head Gestures).
pub const PKT_SET_FEATURES: [u8; 14] = [
    0x04, 0x00, 0x04, 0x00, 0x4D, 0x00, 0xFF, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

/// Subscribe to all asynchronous status notifications (battery, ear detection, listening mode, alerts).
pub const PKT_REQUEST_NOTIFICATIONS: [u8; 10] = [
    0x04, 0x00, 0x04, 0x00, 0x0F, 0x00, 0xFF, 0xFF, 0xFF, 0xFF,
];

/// Enable Head-Tracking IMU stream (RemoteHID / RTBuddy wrapper over opcode 0x17).
pub const PKT_HEAD_TRACKING_START: [u8; 28] = [
    0x04, 0x00, 0x04, 0x00, 0x17, 0x00, 0x00, 0x00, 0x10, 0x00, 0x10, 0x00, 0x08, 0xA1, 0x02, 0x42,
    0x0B, 0x08, 0x0E, 0x10, 0x02, 0x1A, 0x05, 0x01, 0x40, 0x9C, 0x00, 0x00,
];

/// Stop Head-Tracking IMU stream to preserve battery.
pub const PKT_HEAD_TRACKING_STOP: [u8; 29] = [
    0x04, 0x00, 0x04, 0x00, 0x17, 0x00, 0x00, 0x00, 0x10, 0x00, 0x11, 0x00, 0x08, 0x7E, 0x10, 0x02,
    0x42, 0x0B, 0x08, 0x4E, 0x10, 0x02, 0x1A, 0x05, 0x01, 0x00, 0x00, 0x00, 0x00,
];

/// Start sending the microphone over this channel (H2 headphones), leaving stereo sound alone.
pub const PKT_MIC_START: [u8; 19] = [
    0x04, 0x00, 0x04, 0x00, 0x58, 0x00, 0x00, 0x00, 0x09, 0x00, 0x00, 0x01, 0x82, 0x00, 0x00, 0x00,
    0x04, 0x96, 0x00,
];

/// Turn that microphone off.
pub const PKT_MIC_STOP: [u8; 12] = [
    0x04, 0x00, 0x04, 0x00, 0x58, 0x00, 0x00, 0x00, 0x02, 0x00, 0x03, 0x01,
];

// Opcodes (little-endian u16 at bytes 4..6)
pub const OP_BATTERY: u16 = 0x0004;
pub const OP_EAR_DETECTION: u16 = 0x0006;
pub const OP_CONTROL: u16 = 0x0009;
pub const OP_HEAD_TRACKING: u16 = 0x0017;
pub const OP_RENAME: u16 = 0x001A;
pub const OP_METADATA: u16 = 0x001D;
pub const OP_CONVERSATION_ALERT: u16 = 0x004B;
pub const OP_HEARING_ACCOMMODATION: u16 = 0x0053;
pub const OP_MICROPHONE: u16 = 0x0058;

// Control command identifiers (byte 6 when opcode == OP_CONTROL)
pub const CMD_MIC_MODE: u8 = 0x01;
pub const CMD_DOUBLE_TAP_LEFT: u8 = 0x02;
pub const CMD_DOUBLE_TAP_RIGHT: u8 = 0x03;
pub const CMD_EAR_DETECTION_ENABLE: u8 = 0x0A;
pub const CMD_LISTENING_MODE: u8 = 0x0D;
pub const CMD_STEM_HOLD_LEFT: u8 = 0x16;
pub const CMD_STEM_HOLD_RIGHT: u8 = 0x17;
pub const CMD_PRESS_SPEED: u8 = 0x18;
pub const CMD_PRESS_DURATION: u8 = 0x19;
pub const CMD_LISTENING_MODE_CONFIGS: u8 = 0x1A;
pub const CMD_ONE_BUD_ANC: u8 = 0x1B;
pub const CMD_CROWN_DIRECTION: u8 = 0x1C;
pub const CMD_CHIME_VOLUME: u8 = 0x1F;
pub const CMD_ADAPTIVE_VOLUME: u8 = 0x26;
pub const CMD_CONVERSATION_DETECT: u8 = 0x28;
pub const CMD_AUTO_ANC_STRENGTH: u8 = 0x2E;
/// Unlocks "Off" listening mode on AirPods Pro 2/3 & AirPods 4 ANC (iOS 18+ firmware).
pub const CMD_ALLOW_OFF_MODE: u8 = 0x34;
/// Head Gestures (Nod to accept, Shake to decline) on H2 models (Pro 2/3, AirPods 4).
pub const CMD_HEAD_GESTURES: u8 = 0x36;
/// Loud Sound Reduction on AirPods Pro 2/3.
pub const CMD_LOUD_SOUND_REDUCTION: u8 = 0x38;

const BAT_SINGLE: u8 = 0x01;
const BAT_RIGHT: u8 = 0x02;
const BAT_LEFT: u8 = 0x04;
const BAT_CASE: u8 = 0x08;

pub fn is_battery(pkt: &[u8]) -> bool {
    pkt.len() >= 6 && pkt[..4] == AAP_HEADER && u16::from_le_bytes([pkt[4], pkt[5]]) == OP_BATTERY
}

/// Microphone audio, as opposed to the replies to start and stop.
pub fn is_mic_audio(pkt: &[u8]) -> bool {
    pkt.len() >= 8
        && pkt[..4] == AAP_HEADER
        && u16::from_le_bytes([pkt[4], pkt[5]]) == OP_MICROPHONE
        && pkt[6..8] == [0x01, 0x00]
}

/// The AAC-ELD frames in a microphone packet, each with its time in 1/24000 s.
/// Stops at the first one that doesn't fit.
pub fn mic_frames(pkt: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    const HEADER: usize = 22;
    let mut rest = if is_mic_audio(pkt) { pkt.get(HEADER..) } else { None }.unwrap_or_default();
    std::iter::from_fn(move || {
        let (head, tail) = rest.split_at_checked(5)?;
        let len = usize::from(head[4]);
        let (frame, next) = tail.split_at_checked(len).filter(|_| len > 0)?;
        rest = next;
        Some((u32::from_le_bytes([head[0], head[1], head[2], head[3]]), frame))
    })
}

/// Build a standard 11-byte AAP control packet (`04 00 04 00 09 00 <ident> <val> 00 00 00`).
pub fn build_control_packet(ident: u8, data1: u8) -> [u8; 11] {
    [
        AAP_HEADER[0],
        AAP_HEADER[1],
        AAP_HEADER[2],
        AAP_HEADER[3],
        0x09,
        0x00,
        ident,
        data1,
        0x00,
        0x00,
        0x00,
    ]
}

/// Build an on-chip device rename packet (`opcode 0x1A`).
/// Trims and caps at 64 UTF-8 bytes per Apple Bluetooth spec.
pub fn build_rename_packet(name: &str) -> Option<Vec<u8>> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut bytes = trimmed.as_bytes().to_vec();
    if bytes.len() > 64 {
        bytes.truncate(64);
        while !std::str::from_utf8(&bytes).is_ok() && !bytes.is_empty() {
            bytes.pop();
        }
    }
    let len = bytes.len() as u16;
    let mut pkt = Vec::with_capacity(9 + bytes.len());
    pkt.extend_from_slice(&AAP_HEADER);
    pkt.extend_from_slice(&OP_RENAME.to_le_bytes());
    pkt.push(0x01); // sub-command: set name
    pkt.extend_from_slice(&len.to_le_bytes());
    pkt.extend_from_slice(&bytes);
    Some(pkt)
}

/// Build Custom Transparency / Conversation Boost packet (`opcode 0x53`).
pub fn build_custom_transparency_packet(cfg: &CustomTransparencyConfig) -> Vec<u8> {
    let mut pkt = Vec::with_capacity(42);
    pkt.extend_from_slice(&AAP_HEADER);
    pkt.extend_from_slice(&OP_HEARING_ACCOMMODATION.to_le_bytes());
    pkt.extend_from_slice(&[0x01, 0x00]); // version/flags
    pkt.push(if cfg.enabled { 0x01 } else { 0x02 });
    pkt.extend_from_slice(&cfg.amplification.clamp(0.0, 1.0).to_le_bytes());
    pkt.extend_from_slice(&cfg.balance.clamp(-1.0, 1.0).to_le_bytes());
    pkt.extend_from_slice(&cfg.tone.clamp(-1.0, 1.0).to_le_bytes());
    pkt.extend_from_slice(&cfg.ambient_noise_reduction.clamp(0.0, 1.0).to_le_bytes());
    pkt.push(if cfg.conversation_boost { 0x01 } else { 0x02 });
    pkt
}

/// Build a Find My / Play Sound chime trigger packet targeting "left", "right", or "both".
pub fn build_chime_trigger_packet(side: &str) -> [u8; 11] {
    let mask = match side.to_ascii_lowercase().as_str() {
        "left" | "l" => 0x01,
        "right" | "r" => 0x02,
        _ => 0x03,
    };
    // Control sub-command for chime/tone test
    build_control_packet(0x2A, mask)
}

/// Build the initial handshake sequence executed immediately upon L2CAP connect.
pub fn init_sequence(requires_off_unlock: bool) -> Vec<(Vec<u8>, u64)> {
    let mut seq = vec![
        (PKT_HANDSHAKE.to_vec(), 140),
        (PKT_SET_FEATURES.to_vec(), 140),
        (PKT_REQUEST_NOTIFICATIONS.to_vec(), 90),
    ];
    if requires_off_unlock {
        seq.push((build_control_packet(CMD_ALLOW_OFF_MODE, 0x01).to_vec(), 70));
    }
    seq
}

pub fn hex_string(bytes: &[u8]) -> String {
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

/// Parse an incoming AAP frame and mutate `state`. Returns `true` if any observable field changed.
pub fn apply_packet(state: &mut AAPState, data: &[u8], now_ts: f64) -> bool {
    if data.len() < 6 || data[0..4] != AAP_HEADER {
        return false;
    }
    let opcode = u16::from_le_bytes([data[4], data[5]]);
    state.last_update_ts = now_ts;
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
                CMD_LOUD_SOUND_REDUCTION if val == 1 || val == 2 => {
                    state.loud_sound_reduction = Some(val == 1);
                    updated = true;
                }
                CMD_HEAD_GESTURES if val == 1 || val == 2 => {
                    state.head_gestures = Some(val == 1);
                    updated = true;
                }
                CMD_MIC_MODE if val <= 2 => {
                    state.mic_mode = Some(val);
                    updated = true;
                }
                CMD_STEM_HOLD_LEFT | CMD_DOUBLE_TAP_LEFT => {
                    state.stem_left = StemAction::from_raw(val);
                    updated = true;
                }
                CMD_STEM_HOLD_RIGHT | CMD_DOUBLE_TAP_RIGHT => {
                    state.stem_right = StemAction::from_raw(val);
                    updated = true;
                }
                CMD_CROWN_DIRECTION if val == 1 || val == 2 => {
                    state.crown_direction = CrownDirection::from_raw(val);
                    updated = true;
                }
                _ => {}
            }
        }
        OP_HEAD_TRACKING if data.len() >= 55 && !crate::heart::is_list(data) => {
            // Standard AirPods Pro/Max RemoteHID IMU orientation frame:
            // int16 orientation values at payload offsets 43..55 (scaled to degrees).
            let raw_o1 = i16::from_le_bytes([data[43], data[44]]) as f32;
            let raw_o2 = i16::from_le_bytes([data[45], data[46]]) as f32;
            let raw_o3 = i16::from_le_bytes([data[47], data[48]]) as f32;
            let raw_ax = i16::from_le_bytes([data[49], data[50]]) as f32;
            let raw_ay = i16::from_le_bytes([data[51], data[52]]) as f32;
            let raw_az = i16::from_le_bytes([data[53], data[54]]) as f32;

            // Normalize raw sensor units (~180 deg full scale over 32768)
            const SCALE_DEG: f32 = 180.0 / 32768.0;
            const SCALE_G: f32 = 1.0 / 16384.0;

            state.imu.enabled = true;
            state.imu.pitch_deg = (raw_o1 * SCALE_DEG).clamp(-90.0, 90.0);
            state.imu.yaw_deg = (raw_o2 * SCALE_DEG).clamp(-180.0, 180.0);
            state.imu.roll_deg = (raw_o3 * SCALE_DEG).clamp(-90.0, 90.0);
            state.imu.accel_x = raw_ax * SCALE_G;
            state.imu.accel_y = raw_ay * SCALE_G;
            state.imu.accel_z = raw_az * SCALE_G;
            state.imu.seq = state.imu.seq.wrapping_add(1);
            state.imu.timestamp = now_ts;
            updated = true;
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
                } else if (s.contains("AirPods") || s.contains("Beats") || s.contains("Powerbeats"))
                    && state.device_name.is_empty()
                {
                    state.device_name = s;
                    updated = true;
                }
            }
        }
        OP_CONVERSATION_ALERT if data.len() >= 10 => {
            // 04 00 04 00 4B 00 02 00 01 [level]; level 1/2 = speaking, 3 = stopped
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

/// Compute the next listening mode according to the active cycle mask (`listening_mode_configs`).
pub fn next_cycle_mode(state: &AAPState) -> Option<u8> {
    if !state.aap_connected {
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
        .filter(|(_, bit)| state.listening_mode_configs & bit != 0)
        .map(|(m, _)| *m)
        .collect();
    if enabled.is_empty() {
        enabled = vec![MODE_ANC, MODE_TRANSPARENCY];
    }
    let next = match state
        .listening_mode
        .and_then(|cur| enabled.iter().position(|&m| m == cur))
    {
        Some(idx) => enabled[(idx + 1) % enabled.len()],
        None => enabled[0],
    };
    Some(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_microphone_packets() {
        let mut pkt = vec![0x04, 0x00, 0x04, 0x00, 0x58, 0x00, 0x01, 0x00];
        pkt.resize(22, 0);
        pkt.extend([0xD0, 0x02, 0, 0, 2, 0xAA, 0xBB]);
        pkt.extend([0x84, 0x03, 0, 0, 1, 0xCC]);
        let frames: Vec<_> = mic_frames(&pkt).collect();
        assert_eq!(frames, [(720, &[0xAA, 0xBB][..]), (900, &[0xCC][..])]);

        // Cut short, empty, or not audio at all.
        assert_eq!(mic_frames(&pkt[..pkt.len() - 1]).count(), 1);
        assert_eq!(mic_frames(&pkt[..10]).count(), 0);
        assert_eq!(mic_frames(&PKT_MIC_START).count(), 0);
        assert_eq!(mic_frames(&[]).count(), 0);
    }

    #[test]
    fn test_battery_packet_closed_case() {
        let mut st = AAPState::default();
        let pkt = [
            0x04, 0x00, 0x04, 0x00, 0x04, 0x00, 0x03, 0x04, 0x01, 0x5E, 0x02, 0x01, // L=94
            0x02, 0x01, 0x5F, 0x02, 0x01, // R=95
            0x08, 0x01, 0x00, 0x04, 0x01, // Case=0 disconnected
        ];
        assert!(apply_packet(&mut st, &pkt, 100.0));
        assert_eq!(st.left.level, Some(94));
        assert_eq!(st.right.level, Some(95));
        assert!(!st.case.available);
        assert_eq!(st.case.level, None);
    }

    #[test]
    fn test_conversation_alert_no_false_positive() {
        let mut st = AAPState::default();
        let stop_pkt = [0x04, 0x00, 0x04, 0x00, 0x4B, 0x00, 0x02, 0x00, 0x01, 0x03];
        apply_packet(&mut st, &stop_pkt, 1.0);
        assert!(!st.speaking_detected);

        apply_packet(
            &mut st,
            &[0x04, 0x00, 0x04, 0x00, 0x09, 0x00, 0x28, 0x02, 0, 0, 0],
            2.0,
        );
        let start_pkt = [0x04, 0x00, 0x04, 0x00, 0x4B, 0x00, 0x02, 0x00, 0x01, 0x01];
        apply_packet(&mut st, &start_pkt, 3.0);
        assert!(!st.speaking_detected);

        apply_packet(
            &mut st,
            &[0x04, 0x00, 0x04, 0x00, 0x09, 0x00, 0x28, 0x01, 0, 0, 0],
            4.0,
        );
        apply_packet(&mut st, &start_pkt, 5.0);
        assert!(st.speaking_detected);
        apply_packet(&mut st, &stop_pkt, 6.0);
        assert!(!st.speaking_detected);
    }

    #[test]
    fn test_rename_packet_encoding() {
        let pkt = build_rename_packet("Studio Pro").unwrap();
        assert_eq!(&pkt[0..6], &[0x04, 0x00, 0x04, 0x00, 0x1A, 0x00]);
        assert_eq!(pkt[6], 0x01);
        assert_eq!(u16::from_le_bytes([pkt[7], pkt[8]]), 10);
        assert_eq!(&pkt[9..], b"Studio Pro");
    }

    #[test]
    fn test_head_tracking_imu_frame() {
        let mut st = AAPState::default();
        let mut pkt = vec![0u8; 56];
        pkt[0..4].copy_from_slice(&AAP_HEADER);
        pkt[4..6].copy_from_slice(&OP_HEAD_TRACKING.to_le_bytes());
        // Pitch +45 deg (~8192), Yaw -90 deg (~-16384), Roll 0
        pkt[43..45].copy_from_slice(&(8192i16).to_le_bytes());
        pkt[45..47].copy_from_slice(&(-16384i16).to_le_bytes());
        pkt[47..49].copy_from_slice(&(0i16).to_le_bytes());
        assert!(apply_packet(&mut st, &pkt, 42.0));
        assert!(st.imu.enabled);
        assert!((st.imu.pitch_deg - 45.0).abs() < 0.2);
        assert!((st.imu.yaw_deg + 90.0).abs() < 0.2);
    }

    #[test]
    fn test_head_gestures_and_crown() {
        let mut st = AAPState::default();
        assert!(apply_packet(
            &mut st,
            &build_control_packet(CMD_HEAD_GESTURES, 0x01),
            1.0
        ));
        assert_eq!(st.head_gestures, Some(true));
        assert!(apply_packet(
            &mut st,
            &build_control_packet(CMD_CROWN_DIRECTION, 0x02),
            2.0
        ));
        assert_eq!(st.crown_direction, CrownDirection::BackToFront);
    }
}
