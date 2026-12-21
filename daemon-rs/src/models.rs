use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const BAT_STATUS_UNKNOWN: u8 = 0;
pub const BAT_STATUS_CHARGING: u8 = 1;
pub const BAT_STATUS_DISCONNECTED: u8 = 4;

pub const EAR_IN_EAR: u8 = 0;
pub const EAR_OUT_OF_EAR: u8 = 1;

pub const MODE_OFF: u8 = 1;
pub const MODE_ANC: u8 = 2;
pub const MODE_TRANSPARENCY: u8 = 3;
pub const MODE_ADAPTIVE: u8 = 4;

pub fn listening_mode_name(mode: u8) -> &'static str {
    match mode {
        MODE_OFF => "Off",
        MODE_ANC => "Noise Cancellation",
        MODE_TRANSPARENCY => "Transparency",
        MODE_ADAPTIVE => "Adaptive",
        _ => "Unknown",
    }
}

#[allow(dead_code)]
pub fn apple_model_label(product_id: &str, name: &str) -> &'static str {
    match product_id.to_ascii_lowercase().as_str() {
        "0x2002" => "AirPods (1st Gen)",
        "0x200f" => "AirPods (2nd Gen)",
        "0x2013" => "AirPods (3rd Gen)",
        "0x2019" => "AirPods 4",
        "0x201b" => "AirPods 4 (ANC)",
        "0x200e" => "AirPods Pro (1st Gen)",
        "0x2014" => "AirPods Pro 2 (Lightning)",
        "0x2024" => "AirPods Pro 2 (USB-C)",
        "0x2027" => "AirPods Pro 3",
        "0x200a" => "AirPods Max",
        "0x201f" => "AirPods Max (USB-C)",
        _ => {
            let nl = name.to_ascii_lowercase();
            if nl.contains("pro") {
                "AirPods Pro"
            } else if nl.contains("max") {
                "AirPods Max"
            } else if nl.contains("airpods") {
                "AirPods"
            } else {
                "Bluetooth Audio"
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedBattery {
    pub level: u8,
    pub ts: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub preferred_mac: String,
    #[serde(default = "default_true")]
    pub auto_pause: bool,
    #[serde(default = "default_true")]
    pub auto_popup: bool,
    #[serde(default = "default_true")]
    pub notifications: bool,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_low_bat")]
    pub low_battery_warn: u8,
    #[serde(default)]
    pub case_battery_cache: HashMap<String, CachedBattery>,
}

fn default_true() -> bool {
    true
}
fn default_low_bat() -> u8 {
    20
}
fn default_theme() -> String {
    "dark".to_string()
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            preferred_mac: String::new(),
            auto_pause: true,
            auto_popup: true,
            notifications: true,
            theme: default_theme(),
            low_battery_warn: 20,
            case_battery_cache: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BTDevice {
    pub mac: String,
    pub name: String,
    pub connected: bool,
    pub paired: bool,
    pub trusted: bool,
    pub product_id: String,
    pub vendor_id: String,
}

impl BTDevice {
    pub fn is_apple(&self) -> bool {
        let vid = self.vendor_id.to_ascii_lowercase();
        let nl = self.name.to_ascii_lowercase();
        vid == "004c" || vid == "0x004c" || nl.contains("airpods") || nl.contains("beats")
    }

    pub fn is_pro(&self) -> bool {
        let pid = self.product_id.to_ascii_lowercase();
        matches!(pid.as_str(), "0x200e" | "0x2014" | "0x2024" | "0x2027")
            || self.name.to_ascii_lowercase().contains("pro")
    }

    pub fn display_name(&self) -> String {
        let cleaned = self.name.replace(" - Find My", "");
        let trimmed = cleaned.trim();
        if trimmed.is_empty() {
            self.mac.clone()
        } else {
            trimmed.to_string()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AudioStatus {
    pub card_name: String,
    pub active_profile: String,
    pub available_profiles: Vec<String>,
    pub sink_name: String,
    pub is_default_sink: bool,
    pub volume_pct: u8,
    pub muted: bool,
    pub source_name: String,
    pub default_source: String,
    pub is_default_source: bool,
    pub mic_volume_pct: u8,
    pub mic_muted: bool,
    pub laptop_source_name: String,
    pub autoswitch_headset: bool,
}

impl AudioStatus {
    pub fn in_mic_profile(&self) -> bool {
        let p = self.active_profile.to_ascii_lowercase();
        p.contains("headset") || p.contains("hfp") || p.contains("hsp")
    }

    pub fn codec_label(&self) -> String {
        let p = self.active_profile.to_ascii_lowercase();
        if p == "a2dp-sink" {
            "AAC".into()
        } else if p.contains("sbc_xq") || p.contains("sbc-xq") {
            "SBC-XQ".into()
        } else if p.contains("sbc") {
            "SBC".into()
        } else if p.contains("headset-head-unit-cvsd") {
            "HFP·CVSD".into()
        } else if p.contains("headset-head-unit") || p.contains("msbc") {
            "HFP·mSBC".into()
        } else if p.contains("headset") || p.contains("hfp") || p.contains("hsp") {
            "HFP".into()
        } else if p == "off" {
            "Off".into()
        } else if p.is_empty() {
            "—".into()
        } else {
            p.to_ascii_uppercase()
        }
    }

    pub fn best_hfp_profile(&self) -> &'static str {
        for pref in [
            "headset-head-unit",
            "headset-head-unit-msbc",
            "headset-head-unit-cvsd",
        ] {
            if self.available_profiles.iter().any(|p| p == pref) {
                return pref;
            }
        }
        "headset-head-unit"
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatteryInfo {
    pub level: Option<u8>,
    pub status: u8,
    pub charging: bool,
    pub available: bool,
}

impl Default for BatteryInfo {
    fn default() -> Self {
        Self {
            level: None,
            status: BAT_STATUS_UNKNOWN,
            charging: false,
            available: false,
        }
    }
}

impl BatteryInfo {
    pub fn from_raw(level: u8, status: u8) -> Self {
        // Apple sends (level=0, status=0x04) when the case lid is closed / sleeping
        if status == BAT_STATUS_DISCONNECTED && level == 0 {
            return Self {
                level: None,
                status,
                charging: false,
                available: false,
            };
        }
        let clean = if level <= 100 { Some(level) } else { None };
        let available = clean.is_some() && status != BAT_STATUS_DISCONNECTED;
        Self {
            level: clean,
            status,
            charging: status == BAT_STATUS_CHARGING,
            available,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AAPState {
    pub aap_connected: bool,
    pub last_error: String,
    pub left: BatteryInfo,
    pub right: BatteryInfo,
    pub case: BatteryInfo,
    pub primary_ear: u8,
    pub secondary_ear: u8,
    pub ear_data_received: bool,
    pub listening_mode: Option<u8>,
    pub listening_mode_configs: u8,
    pub auto_anc_strength: u8,
    pub chime_volume: u8,
    pub conversation_detect: Option<bool>,
    pub adaptive_volume: Option<bool>,
    pub one_bud_anc: Option<bool>,
    pub mic_mode: Option<u8>,
    pub speaking_detected: bool,
    pub firmware: String,
    pub model_number: String,
    pub serial: String,
    pub device_name: String,
    pub last_update_ts: f64,
}

impl Default for AAPState {
    fn default() -> Self {
        Self {
            aap_connected: false,
            last_error: String::new(),
            left: BatteryInfo::default(),
            right: BatteryInfo::default(),
            case: BatteryInfo::default(),
            primary_ear: EAR_OUT_OF_EAR,
            secondary_ear: EAR_OUT_OF_EAR,
            ear_data_received: false,
            listening_mode: None,
            listening_mode_configs: 0x0E,
            auto_anc_strength: 50,
            chime_volume: 100,
            conversation_detect: None,
            adaptive_volume: None,
            one_bud_anc: None,
            mic_mode: None,
            speaking_detected: false,
            firmware: String::new(),
            model_number: String::new(),
            serial: String::new(),
            device_name: String::new(),
            last_update_ts: 0.0,
        }
    }
}

impl AAPState {
    pub fn in_ear_count(&self) -> u8 {
        if !self.ear_data_received {
            return 0;
        }
        let mut n = 0;
        if self.primary_ear == EAR_IN_EAR {
            n += 1;
        }
        if self.secondary_ear == EAR_IN_EAR {
            n += 1;
        }
        n
    }

    pub fn min_bud_battery(&self) -> Option<u8> {
        let mut levels = Vec::with_capacity(2);
        if self.left.available {
            if let Some(l) = self.left.level {
                levels.push(l);
            }
        }
        if self.right.available {
            if let Some(r) = self.right.level {
                levels.push(r);
            }
        }
        levels.into_iter().min()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct StateSnapshot {
    pub timestamp: f64,
    pub backend: &'static str,
    pub config: AppConfig,
    pub devices: Vec<BTDevice>,
    pub active_mac: String,
    pub device: Option<BTDevice>,
    pub audio: AudioStatus,
    pub aap: AAPState,
    pub packet_log: Vec<String>,
}
