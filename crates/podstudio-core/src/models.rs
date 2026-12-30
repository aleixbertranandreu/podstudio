//! Complete Apple AirPods & Beats (W1 / H1 / H2) hardware catalog and capability matrix.
//!
//! Every model defines its exact supported AAP features and form factor so desktop UIs
//! automatically adapt without showing unavailable controls.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FormFactor {
    #[default]
    InEarPro,
    OpenBuds,
    OverEarMax,
    BeatsInEar,
    BeatsOverEar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ChipFamily {
    W1,
    H1,
    H2,
    BeatsCustom,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceCapabilities {
    pub has_anc: bool,
    pub has_transparency: bool,
    pub has_adaptive: bool,
    pub has_conversation_awareness: bool,
    pub has_adaptive_volume: bool,
    pub has_one_bud_anc: bool,
    pub has_ear_detection: bool,
    pub has_case_battery: bool,
    pub single_battery: bool,
    pub has_head_tracking: bool,
    pub has_heart_rate: bool,
    pub has_head_gestures: bool,
    pub has_digital_crown: bool,
    pub has_stem_controls: bool,
    pub has_double_tap: bool,
    pub has_custom_transparency: bool,
    pub has_loud_sound_reduction: bool,
    pub requires_off_mode_unlock: bool,
}

impl Default for DeviceCapabilities {
    fn default() -> Self {
        Self::generic_airpods()
    }
}

impl DeviceCapabilities {
    pub const fn generic_airpods() -> Self {
        Self {
            has_anc: false,
            has_transparency: false,
            has_adaptive: false,
            has_conversation_awareness: false,
            has_adaptive_volume: false,
            has_one_bud_anc: false,
            has_ear_detection: true,
            has_case_battery: true,
            single_battery: false,
            has_head_tracking: false,
            has_heart_rate: false,
            has_head_gestures: false,
            has_digital_crown: false,
            has_stem_controls: false,
            has_double_tap: true,
            has_custom_transparency: false,
            has_loud_sound_reduction: false,
            requires_off_mode_unlock: false,
        }
    }

    pub const fn airpods_3_or_4() -> Self {
        Self {
            has_anc: false,
            has_transparency: false,
            has_adaptive: false,
            has_conversation_awareness: false,
            has_adaptive_volume: false,
            has_one_bud_anc: false,
            has_ear_detection: true,
            has_case_battery: true,
            single_battery: false,
            has_head_tracking: true,
            has_heart_rate: false,
            has_head_gestures: false,
            has_digital_crown: false,
            has_stem_controls: true,
            has_double_tap: false,
            has_custom_transparency: false,
            has_loud_sound_reduction: false,
            requires_off_mode_unlock: false,
        }
    }

    pub const fn airpods_4_anc() -> Self {
        Self {
            has_anc: true,
            has_transparency: true,
            has_adaptive: true,
            has_conversation_awareness: true,
            has_adaptive_volume: true,
            has_one_bud_anc: true,
            has_ear_detection: true,
            has_case_battery: true,
            single_battery: false,
            has_head_tracking: true,
            has_heart_rate: false,
            has_head_gestures: true,
            has_digital_crown: false,
            has_stem_controls: true,
            has_double_tap: false,
            has_custom_transparency: true,
            has_loud_sound_reduction: false,
            requires_off_mode_unlock: true,
        }
    }

    pub const fn airpods_pro_1() -> Self {
        Self {
            has_anc: true,
            has_transparency: true,
            has_adaptive: false,
            has_conversation_awareness: false,
            has_adaptive_volume: false,
            has_one_bud_anc: true,
            has_ear_detection: true,
            has_case_battery: true,
            single_battery: false,
            has_head_tracking: true,
            has_heart_rate: false,
            has_head_gestures: false,
            has_digital_crown: false,
            has_stem_controls: true,
            has_double_tap: false,
            has_custom_transparency: true,
            has_loud_sound_reduction: false,
            requires_off_mode_unlock: false,
        }
    }

    pub const fn airpods_pro_h2() -> Self {
        Self {
            has_anc: true,
            has_transparency: true,
            has_adaptive: true,
            has_conversation_awareness: true,
            has_adaptive_volume: true,
            has_one_bud_anc: true,
            has_ear_detection: true,
            has_case_battery: true,
            single_battery: false,
            has_head_tracking: true,
            has_heart_rate: false,
            has_head_gestures: true,
            has_digital_crown: false,
            has_stem_controls: true,
            has_double_tap: false,
            has_custom_transparency: true,
            has_loud_sound_reduction: true,
            requires_off_mode_unlock: true,
        }
    }

    pub const fn airpods_max() -> Self {
        Self {
            has_anc: true,
            has_transparency: true,
            has_adaptive: false,
            has_conversation_awareness: false,
            has_adaptive_volume: false,
            has_one_bud_anc: false,
            has_ear_detection: true,
            has_case_battery: false,
            single_battery: true,
            has_head_tracking: true,
            has_heart_rate: false,
            has_head_gestures: false,
            has_digital_crown: true,
            has_stem_controls: false,
            has_double_tap: false,
            has_custom_transparency: true,
            has_loud_sound_reduction: false,
            requires_off_mode_unlock: false,
        }
    }

    pub const fn beats_in_ear_anc() -> Self {
        Self {
            has_anc: true,
            has_transparency: true,
            has_adaptive: false,
            has_conversation_awareness: false,
            has_adaptive_volume: false,
            has_one_bud_anc: true,
            has_ear_detection: true,
            has_case_battery: true,
            single_battery: false,
            has_head_tracking: true,
            has_heart_rate: false,
            has_head_gestures: false,
            has_digital_crown: false,
            has_stem_controls: true,
            has_double_tap: false,
            has_custom_transparency: false,
            has_loud_sound_reduction: false,
            requires_off_mode_unlock: false,
        }
    }

    pub const fn beats_in_ear_basic() -> Self {
        Self {
            has_anc: false,
            has_transparency: false,
            has_adaptive: false,
            has_conversation_awareness: false,
            has_adaptive_volume: false,
            has_one_bud_anc: false,
            has_ear_detection: true,
            has_case_battery: true,
            single_battery: false,
            has_head_tracking: false,
            has_heart_rate: false,
            has_head_gestures: false,
            has_digital_crown: false,
            has_stem_controls: false,
            has_double_tap: false,
            has_custom_transparency: false,
            has_loud_sound_reduction: false,
            requires_off_mode_unlock: false,
        }
    }

    pub const fn beats_over_ear_anc() -> Self {
        Self {
            has_anc: true,
            has_transparency: true,
            has_adaptive: false,
            has_conversation_awareness: false,
            has_adaptive_volume: false,
            has_one_bud_anc: false,
            has_ear_detection: false,
            has_case_battery: false,
            single_battery: true,
            has_head_tracking: true,
            has_heart_rate: false,
            has_head_gestures: false,
            has_digital_crown: false,
            has_stem_controls: false,
            has_double_tap: false,
            has_custom_transparency: false,
            has_loud_sound_reduction: false,
            requires_off_mode_unlock: false,
        }
    }

    pub const fn beats_over_ear_basic() -> Self {
        Self {
            has_anc: false,
            has_transparency: false,
            has_adaptive: false,
            has_conversation_awareness: false,
            has_adaptive_volume: false,
            has_one_bud_anc: false,
            has_ear_detection: false,
            has_case_battery: false,
            single_battery: true,
            has_head_tracking: false,
            has_heart_rate: false,
            has_head_gestures: false,
            has_digital_crown: false,
            has_stem_controls: false,
            has_double_tap: false,
            has_custom_transparency: false,
            has_loud_sound_reduction: false,
            requires_off_mode_unlock: false,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct AppleModelSpec {
    /// Bluetooth SIG Product ID under Apple Vendor ID 0x004C (e.g., 0x2027 for AirPods Pro 3).
    pub product_id: u16,
    /// Apple Continuity BLE 0x07 big-endian 16-bit model identifier (byte-swapped PID in ads).
    pub ble_model_id: u16,
    pub name: &'static str,
    pub short_name: &'static str,
    pub chip: ChipFamily,
    pub form_factor: FormFactor,
    /// Asset family key used by the desktop UI ("airpods_pro", "airpods_open", "airpods_max", "beats_inear", "beats_overear").
    pub asset_key: &'static str,
    pub capabilities: DeviceCapabilities,
}

const fn spec(
    product_id: u16,
    name: &'static str,
    short_name: &'static str,
    chip: ChipFamily,
    form_factor: FormFactor,
    asset_key: &'static str,
    capabilities: DeviceCapabilities,
) -> AppleModelSpec {
    AppleModelSpec {
        product_id,
        ble_model_id: product_id.swap_bytes(),
        name,
        short_name,
        chip,
        form_factor,
        asset_key,
        capabilities,
    }
}

/// Comprehensive catalog of Apple AirPods & Beats audio accessories across W1, H1, H2, and custom silicon.
pub const APPLE_ECOSYSTEM_CATALOG: &[AppleModelSpec] = &[
    // ─── AirPods (Open-Ear) ─────────────────────────────────────────────
    spec(
        0x2002,
        "AirPods (1st Gen)",
        "AirPods 1",
        ChipFamily::W1,
        FormFactor::OpenBuds,
        "airpods_open",
        DeviceCapabilities::generic_airpods(),
    ),
    spec(
        0x200F,
        "AirPods (2nd Gen)",
        "AirPods 2",
        ChipFamily::H1,
        FormFactor::OpenBuds,
        "airpods_open",
        DeviceCapabilities::generic_airpods(),
    ),
    spec(
        0x2013,
        "AirPods (3rd Gen)",
        "AirPods 3",
        ChipFamily::H1,
        FormFactor::OpenBuds,
        "airpods_open",
        DeviceCapabilities::airpods_3_or_4(),
    ),
    spec(
        0x2019,
        "AirPods 4",
        "AirPods 4",
        ChipFamily::H2,
        FormFactor::OpenBuds,
        "airpods_open",
        DeviceCapabilities {
            has_head_gestures: true,
            ..DeviceCapabilities::airpods_3_or_4()
        },
    ),
    spec(
        0x201B,
        "AirPods 4 (ANC)",
        "AirPods 4 ANC",
        ChipFamily::H2,
        FormFactor::OpenBuds,
        "airpods_open",
        DeviceCapabilities::airpods_4_anc(),
    ),
    spec(
        0x2036,
        "AirPods 5",
        "AirPods 5",
        ChipFamily::H2,
        FormFactor::OpenBuds,
        "airpods_open",
        DeviceCapabilities::airpods_4_anc(),
    ),
    spec(
        0x2030,
        "AirPods 5 (Wireless Charging)",
        "AirPods 5",
        ChipFamily::H2,
        FormFactor::OpenBuds,
        "airpods_open",
        DeviceCapabilities::airpods_4_anc(),
    ),
    // ─── AirPods Pro ────────────────────────────────────────────────────
    spec(
        0x200E,
        "AirPods Pro (1st Gen)",
        "AirPods Pro",
        ChipFamily::H1,
        FormFactor::InEarPro,
        "airpods_pro",
        DeviceCapabilities::airpods_pro_1(),
    ),
    spec(
        0x2014,
        "AirPods Pro 2 (Lightning)",
        "AirPods Pro 2",
        ChipFamily::H2,
        FormFactor::InEarPro,
        "airpods_pro",
        DeviceCapabilities::airpods_pro_h2(),
    ),
    spec(
        0x2024,
        "AirPods Pro 2 (USB-C)",
        "AirPods Pro 2",
        ChipFamily::H2,
        FormFactor::InEarPro,
        "airpods_pro",
        DeviceCapabilities::airpods_pro_h2(),
    ),
    spec(
        0x2027,
        "AirPods Pro 3",
        "AirPods Pro 3",
        ChipFamily::H2,
        FormFactor::InEarPro,
        "airpods_pro",
        DeviceCapabilities::airpods_pro_h2(),
    ),
    // ─── AirPods Max ────────────────────────────────────────────────────
    spec(
        0x200A,
        "AirPods Max (Lightning)",
        "AirPods Max",
        ChipFamily::H1,
        FormFactor::OverEarMax,
        "airpods_max",
        DeviceCapabilities::airpods_max(),
    ),
    spec(
        0x201F,
        "AirPods Max (USB-C)",
        "AirPods Max",
        ChipFamily::H1,
        FormFactor::OverEarMax,
        "airpods_max",
        DeviceCapabilities::airpods_max(),
    ),
    spec(
        0x202D,
        "AirPods Max 2",
        "AirPods Max 2",
        ChipFamily::H2,
        FormFactor::OverEarMax,
        "airpods_max",
        DeviceCapabilities {
            has_adaptive: true,
            has_conversation_awareness: true,
            has_adaptive_volume: true,
            ..DeviceCapabilities::airpods_max()
        },
    ),
    // ─── Beats In-Ear (W1 / H1 / H2 / Beats Custom) ─────────────────────
    spec(
        0x2003,
        "Powerbeats³",
        "Powerbeats³",
        ChipFamily::W1,
        FormFactor::BeatsInEar,
        "beats_inear",
        DeviceCapabilities::beats_over_ear_basic(),
    ),
    spec(
        0x2005,
        "BeatsX",
        "BeatsX",
        ChipFamily::W1,
        FormFactor::BeatsInEar,
        "beats_inear",
        DeviceCapabilities::beats_over_ear_basic(),
    ),
    spec(
        0x200B,
        "Powerbeats Pro",
        "Powerbeats Pro",
        ChipFamily::H1,
        FormFactor::BeatsInEar,
        "beats_inear",
        DeviceCapabilities::beats_in_ear_basic(),
    ),
    spec(
        0x200D,
        "Powerbeats",
        "Powerbeats",
        ChipFamily::H1,
        FormFactor::BeatsInEar,
        "beats_inear",
        DeviceCapabilities::beats_over_ear_basic(),
    ),
    spec(
        0x2010,
        "Beats Flex",
        "Beats Flex",
        ChipFamily::W1,
        FormFactor::BeatsInEar,
        "beats_inear",
        DeviceCapabilities::beats_over_ear_basic(),
    ),
    spec(
        0x2011,
        "Beats Studio Buds",
        "Studio Buds",
        ChipFamily::BeatsCustom,
        FormFactor::BeatsInEar,
        "beats_inear",
        DeviceCapabilities::beats_in_ear_anc(),
    ),
    spec(
        0x2012,
        "Beats Fit Pro",
        "Beats Fit Pro",
        ChipFamily::H1,
        FormFactor::BeatsInEar,
        "beats_inear",
        DeviceCapabilities::beats_in_ear_anc(),
    ),
    spec(
        0x2016,
        "Beats Studio Buds +",
        "Studio Buds +",
        ChipFamily::BeatsCustom,
        FormFactor::BeatsInEar,
        "beats_inear",
        DeviceCapabilities::beats_in_ear_anc(),
    ),
    spec(
        0x2026,
        "Beats Solo Buds",
        "Solo Buds",
        ChipFamily::BeatsCustom,
        FormFactor::BeatsInEar,
        "beats_inear",
        DeviceCapabilities::beats_in_ear_basic(),
    ),
    spec(
        0x2028,
        "Powerbeats Pro 2",
        "Powerbeats Pro 2",
        ChipFamily::H2,
        FormFactor::BeatsInEar,
        "beats_inear",
        DeviceCapabilities::airpods_pro_h2(),
    ),
    spec(
        0x201D,
        "Powerbeats Pro 2",
        "Powerbeats Pro 2",
        ChipFamily::H2,
        FormFactor::BeatsInEar,
        "beats_inear",
        DeviceCapabilities::airpods_pro_h2(),
    ),
    spec(
        0x202F,
        "Powerbeats Fit",
        "Powerbeats Fit",
        ChipFamily::Unknown,
        FormFactor::BeatsInEar,
        "beats_inear",
        DeviceCapabilities::beats_in_ear_anc(),
    ),
    // ─── Beats Over-Ear / On-Ear ────────────────────────────────────────
    spec(
        0x2006,
        "Beats Solo³",
        "Beats Solo³",
        ChipFamily::W1,
        FormFactor::BeatsOverEar,
        "beats_overear",
        DeviceCapabilities::beats_over_ear_basic(),
    ),
    spec(
        0x2009,
        "Beats Studio³",
        "Beats Studio³",
        ChipFamily::W1,
        FormFactor::BeatsOverEar,
        "beats_overear",
        DeviceCapabilities::beats_over_ear_anc(),
    ),
    spec(
        0x200C,
        "Beats Solo Pro",
        "Beats Solo Pro",
        ChipFamily::H1,
        FormFactor::BeatsOverEar,
        "beats_overear",
        DeviceCapabilities::beats_over_ear_anc(),
    ),
    spec(
        0x2017,
        "Beats Studio Pro",
        "Studio Pro",
        ChipFamily::BeatsCustom,
        FormFactor::BeatsOverEar,
        "beats_overear",
        DeviceCapabilities::beats_over_ear_anc(),
    ),
    spec(
        0x2025,
        "Beats Solo 4",
        "Beats Solo 4",
        ChipFamily::BeatsCustom,
        FormFactor::BeatsOverEar,
        "beats_overear",
        DeviceCapabilities {
            has_head_tracking: true,
            has_heart_rate: false,
            ..DeviceCapabilities::beats_over_ear_basic()
        },
    ),
];

pub fn lookup_by_product_id(pid: u16) -> Option<&'static AppleModelSpec> {
    APPLE_ECOSYSTEM_CATALOG.iter().find(|m| m.product_id == pid)
}

pub fn lookup_by_product_id_str(pid_str: &str) -> Option<&'static AppleModelSpec> {
    let cleaned = pid_str
        .trim()
        .trim_start_matches("0x")
        .trim_start_matches("0X");
    let pid = u16::from_str_radix(cleaned, 16).ok()?;
    lookup_by_product_id(pid)
}

/// Look up using the 2-byte big-endian model ID inside Apple Continuity BLE (`0x004C` type `0x07`).
/// Accepts either wire byte-swapped (`0x2720`) or normalized (`0x2027`).
pub fn lookup_by_ble_model_id(raw_be: u16) -> Option<&'static AppleModelSpec> {
    APPLE_ECOSYSTEM_CATALOG
        .iter()
        .find(|m| m.ble_model_id == raw_be || m.product_id == raw_be)
}

/// Heuristic fallback when BlueZ/Windows only exposes a friendly device name.
pub fn lookup_by_name(name: &str) -> AppleModelSpec {
    let n = name.to_ascii_lowercase();
    if n.contains("pro 3") {
        return *lookup_by_product_id(0x2027).unwrap();
    }
    if n.contains("pro 2") {
        return *lookup_by_product_id(0x2024).unwrap();
    }
    if n.contains("pro") && n.contains("airpods") {
        return *lookup_by_product_id(0x2027).unwrap();
    }
    if n.contains("max") && n.contains("airpods") {
        return *lookup_by_product_id(0x201F).unwrap();
    }
    if n.contains("airpods 4") {
        return *lookup_by_product_id(0x201B).unwrap();
    }
    if n.contains("airpods") {
        return *lookup_by_product_id(0x2013).unwrap();
    }
    if n.contains("fit pro") {
        return *lookup_by_product_id(0x2012).unwrap();
    }
    if n.contains("powerbeats pro 2") {
        return *lookup_by_product_id(0x2028).unwrap();
    }
    if n.contains("powerbeats") {
        return *lookup_by_product_id(0x200B).unwrap();
    }
    if n.contains("studio pro") {
        return *lookup_by_product_id(0x2017).unwrap();
    }
    if n.contains("studio buds") {
        return *lookup_by_product_id(0x2016).unwrap();
    }
    if n.contains("solo 4") {
        return *lookup_by_product_id(0x2025).unwrap();
    }
    if n.contains("beats") {
        return *lookup_by_product_id(0x2017).unwrap();
    }
    spec(
        0x0000,
        "Bluetooth Audio",
        "Audio",
        ChipFamily::Unknown,
        FormFactor::InEarPro,
        "airpods_pro",
        DeviceCapabilities::generic_airpods(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_catalog_lookup_airpods_pro_3() {
        let pro3 = lookup_by_product_id_str("0x2027").unwrap();
        assert_eq!(pro3.name, "AirPods Pro 3");
        assert_eq!(pro3.ble_model_id, 0x2720);
        assert!(pro3.capabilities.has_adaptive);
        assert!(pro3.capabilities.requires_off_mode_unlock);
        assert!(pro3.capabilities.has_head_gestures);
        assert_eq!(lookup_by_ble_model_id(0x2720).unwrap().product_id, 0x2027);
    }

    #[test]
    fn test_catalog_beats_and_max() {
        let max = lookup_by_product_id(0x201F).unwrap();
        assert!(max.capabilities.single_battery);
        assert!(max.capabilities.has_digital_crown);
        assert!(!max.capabilities.has_case_battery);
        assert_eq!(max.asset_key, "airpods_max");

        let fit_pro = lookup_by_product_id(0x2012).unwrap();
        assert_eq!(fit_pro.name, "Beats Fit Pro");
        assert_eq!(fit_pro.asset_key, "beats_inear");
        assert!(fit_pro.capabilities.has_anc);
        assert!(!fit_pro.capabilities.has_adaptive);
    }
}
