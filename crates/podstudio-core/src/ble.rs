//! Apple Continuity BLE (`Company ID 0x004C`, Type `0x07` Proximity Pairing) decoder.
//!
//! Enables zero-driver Case/Left/Right battery reading and instant iOS-style open-lid
//! proximity pop-ups on both Linux (BlueZ D-Bus ManufacturerData) and Windows
//! (WinRT `BluetoothLEAdvertisementWatcher`).

use crate::models::lookup_by_ble_model_id;
use crate::state::{BatteryInfo, BleProximityEvent};

/// Apple Bluetooth SIG Company Identifier.
pub const APPLE_COMPANY_ID: u16 = 0x004C;
/// Continuity Message Type for Proximity Pairing / AirPods & Beats Status.
pub const CONTINUITY_PROXIMITY_PAIRING: u8 = 0x07;

/// Decode a raw Apple manufacturer-data payload (excluding the 2-byte `0x004C` company ID).
///
/// Typical paired-mode layout (27 bytes):
/// - `data[0]`: `0x07` (Proximity Pairing)
/// - `data[1]`: length (typically `0x19` = 25)
/// - `data[2]`: mode (`0x01` = paired/status broadcast, `0x00` = pairing mode)
/// - `data[3..5]`: big-endian 16-bit model ID (e.g., `0x27 0x20` for AirPods Pro 3 `0x2027`)
/// - `data[5]`: status flags (bit 5 = flip primary bud; bits 1 & 3 = in-ear flags)
/// - `data[6]`: earbuds battery nibbles (`high` & `low` 0..=10 -> 0..=100%, `0x0F` = unavailable)
/// - `data[7]`: low nibble = case battery (0..=10), bit 4 = left charging, bit 5 = right charging, bit 6 = case charging
/// - `data[8]`: lid open state & rolling open counter (bit 3 = closed, bits 0-2 = times opened)
pub fn parse_apple_continuity(
    address: &str,
    rssi: i16,
    data: &[u8],
    now_ts: f64,
) -> Option<BleProximityEvent> {
    // Manufacturer data can contain multiple TLV Continuity records; scan for Type 0x07.
    let mut off = 0usize;
    while off + 2 <= data.len() {
        let rec_type = data[off];
        let rec_len = data[off + 1] as usize;
        if rec_type == CONTINUITY_PROXIMITY_PAIRING && rec_len >= 9 && off + 2 + rec_len <= data.len()
        {
            let body = &data[off + 2..off + 2 + rec_len];
            return parse_proximity_body(address, rssi, body, now_ts);
        }
        if rec_len == 0 {
            break;
        }
        off = off.saturating_add(2 + rec_len);
    }
    None
}

fn parse_proximity_body(
    address: &str,
    rssi: i16,
    body: &[u8],
    now_ts: f64,
) -> Option<BleProximityEvent> {
    if body.len() < 7 {
        return None;
    }
    let mode = body[0];
    let is_pairing_mode = mode == 0x00;
    let raw_model_be = u16::from_be_bytes([body[1], body[2]]);
    let spec = lookup_by_ble_model_id(raw_model_be)?;

    let status = body[3];
    let flipped = (status & 0x20) == 0;
    let primary_in_ear = (status & 0x02) != 0;
    let secondary_in_ear = (status & 0x08) != 0;
    let (left_in_ear, right_in_ear) = if flipped {
        (secondary_in_ear, primary_in_ear)
    } else {
        (primary_in_ear, secondary_in_ear)
    };

    let pods_bat = body[4];
    let hi_nib = (pods_bat >> 4) & 0x0F;
    let lo_nib = pods_bat & 0x0F;

    let flags_case = body[5];
    let case_nib = flags_case & 0x0F;
    let chg_primary = (flags_case & 0x10) != 0;
    let chg_secondary = (flags_case & 0x20) != 0;
    let chg_case = (flags_case & 0x40) != 0;

    let (left_nib, right_nib, left_chg, right_chg) = if flipped {
        (lo_nib, hi_nib, chg_secondary, chg_primary)
    } else {
        (hi_nib, lo_nib, chg_primary, chg_secondary)
    };

    let lid_byte = body[6];
    // Bit 3 is set while the lid is closed. The case only reports its battery through
    // an earbud that's inside it, so without a level there's no lid to speak of.
    let lid_open = (lid_byte & 0x08) == 0 && case_nib <= 10;
    let lid_counter = lid_byte & 0x07;

    let (left, right, case_bat) = if spec.capabilities.single_battery {
        let single = BatteryInfo::from_ble_nibble(hi_nib.min(lo_nib), chg_primary || chg_secondary);
        (single.clone(), single, BatteryInfo::default())
    } else {
        (
            BatteryInfo::from_ble_nibble(left_nib, left_chg),
            BatteryInfo::from_ble_nibble(right_nib, right_chg),
            BatteryInfo::from_ble_nibble(case_nib, chg_case),
        )
    };

    Some(BleProximityEvent {
        address: address.to_ascii_uppercase(),
        product_id: spec.product_id,
        model_name: spec.name.to_string(),
        asset_key: spec.asset_key.to_string(),
        form_factor: spec.form_factor,
        rssi,
        left,
        right,
        case_bat,
        lid_open: lid_open && spec.capabilities.has_case_battery,
        lid_counter,
        left_in_ear,
        right_in_ear,
        is_pairing_mode,
        connected: false,
        timestamp: now_ts,
    })
}

/// Stateful hysteresis detector that fires `true` once per lid-open gesture when a nearby
/// Apple case opens (RSSI >= threshold and lid counter advances or transitions closed -> open).
#[derive(Debug, Default)]
pub struct OpenLidDetector {
    last_counter: Option<u8>,
    pub last_trigger_ts: f64,
    pub rssi_threshold: i16,
    pub cooldown_secs: f64,
}

impl OpenLidDetector {
    pub fn new(rssi_threshold: i16, cooldown_secs: f64) -> Self {
        Self {
            last_counter: None,
            last_trigger_ts: 0.0,
            rssi_threshold,
            cooldown_secs,
        }
    }

    pub fn observe(&mut self, ev: &BleProximityEvent) -> bool {
        if ev.rssi < self.rssi_threshold {
            return false;
        }
        if !ev.lid_open {
            self.last_counter = None;
            return false;
        }
        let changed = self.last_counter.is_none_or(|prev| prev != ev.lid_counter);
        self.last_counter = Some(ev.lid_counter);
        changed && self.trigger(ev.timestamp)
    }

    /// Something else noticed the lid opening. False if it was shown a moment ago.
    pub fn trigger(&mut self, now: f64) -> bool {
        let due = now - self.last_trigger_ts >= self.cooldown_secs;
        if due {
            self.last_trigger_ts = now;
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_decode_airpods_pro_3_ble_continuity() {
        // Type 0x07, len 0x19 (25 bytes), mode 0x01, model 0x2720 (AirPods Pro 3),
        // status 0x20 (not flipped), pods 0x9A (L=90%, R=100%), case=80% + case charging (0x48), lid=0x03
        let mut payload = vec![0x07, 0x19, 0x01, 0x27, 0x20, 0x20, 0x9A, 0x48, 0x03];
        payload.resize(27, 0x00);

        let ev = parse_apple_continuity("AA:BB:CC:DD:EE:03", -48, &payload, 100.0).unwrap();
        assert_eq!(ev.product_id, 0x2027);
        assert_eq!(ev.model_name, "AirPods Pro 3");
        assert_eq!(ev.left.level, Some(90));
        assert_eq!(ev.right.level, Some(100));
        assert_eq!(ev.case_bat.level, Some(80));
        assert!(ev.case_bat.charging);
        assert!(ev.lid_open);

        let mut det = OpenLidDetector::new(-65, 8.0);
        assert!(det.observe(&ev));
        // Duplicate frame with same lid counter should not re-trigger
        assert!(!det.observe(&ev));

        // Closed: no pop-up. Opened again later: one more.
        payload[8] = 0x0B;
        let closed = parse_apple_continuity("AA:BB:CC:DD:EE:03", -48, &payload, 110.0).unwrap();
        assert!(!closed.lid_open);
        assert!(!det.observe(&closed));
        payload[8] = 0x04;
        let again = parse_apple_continuity("AA:BB:CC:DD:EE:03", -48, &payload, 120.0).unwrap();
        assert!(det.observe(&again));

        // Earbuds away from the case: no level, so no lid.
        payload[7] = 0x0F;
        let away = parse_apple_continuity("AA:BB:CC:DD:EE:03", -48, &payload, 140.0).unwrap();
        assert!(!away.lid_open);
    }
}
