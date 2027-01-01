//! Shared domain state, configuration, telemetry snapshots, and IPC commands for PodStudio v2.

use crate::heart::HeartRate;
use crate::models::{ChipFamily, 
    lookup_by_name, lookup_by_product_id_str, AppleModelSpec, DeviceCapabilities, FormFactor,
};
use crate::proximity::ProximityKeys;
use crate::sharing::Sharing;
use crate::transparency::Transparency;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// AirPods Pro 3 and Powerbeats Pro 2.
const HEART_RATE_MODELS: [u16; 2] = [0x2027, 0x201D];

pub const BAT_STATUS_UNKNOWN: u8 = 0;
pub const BAT_STATUS_CHARGING: u8 = 1;
pub const BAT_STATUS_DISCHARGING: u8 = 2;
pub const BAT_STATUS_DISCONNECTED: u8 = 4;

pub const EAR_IN_EAR: u8 = 0;
pub const EAR_OUT_OF_EAR: u8 = 1;
pub const EAR_IN_CASE: u8 = 2;
pub const EAR_DISCONNECTED: u8 = 3;

pub const MODE_OFF: u8 = 1;
pub const MODE_ANC: u8 = 2;
pub const MODE_TRANSPARENCY: u8 = 3;
pub const MODE_ADAPTIVE: u8 = 4;

pub const MIC_AUTO: u8 = 0;
pub const MIC_LEFT: u8 = 1;
pub const MIC_RIGHT: u8 = 2;

pub fn listening_mode_name(mode: u8) -> &'static str {
    match mode {
        MODE_OFF => "Off",
        MODE_ANC => "Noise Cancellation",
        MODE_TRANSPARENCY => "Transparency",
        MODE_ADAPTIVE => "Adaptive",
        _ => "Unknown",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrownDirection {
    /// Reversed.
    BackToFront = 1,
    FrontToBack = 2,
}

impl CrownDirection {
    pub fn from_raw(v: u8) -> Option<Self> {
        match v {
            1 => Some(Self::BackToFront),
            2 => Some(Self::FrontToBack),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DriverStatus {
    /// Linux native BlueZ L2CAP PSM 0x1001 socket (zero driver needed).
    #[default]
    NativeLinuxL2cap,
    /// Windows KMDF L2CAP bridge driver (`PodStudioAAP.sys`) active & ready.
    WindowsKmdfActive,
    /// Windows driverless mode: BLE Continuity 0x004C + WASAPI + SMTC active (no L2CAP ANC write).
    WindowsBleOnly,
    /// Bluetooth adapter unavailable or offline.
    Unavailable,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MicTestProgress {
    pub phase: String, // "recording" | "playing" | "done" | "error"
    pub level: f32,
    pub progress: f32,
}

/// Keyboard shortcuts that work in any app, such as `Ctrl+Alt+P` (Windows). None until the user
/// chooses them: on many keyboards, Ctrl+Alt is how letters' third symbols are typed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct HotkeyConfig {
    pub toggle_popover: String,
    pub cycle_mode: String,
}

/// How far the driver got.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DriverState {
    #[default]
    Missing,
    /// It's in Windows, and starts when the headphones connect.
    Copied,
    /// It's in Windows, which has to restart to take it.
    Restart,
    /// It's in Windows, which doesn't start it.
    Stopped,
    Working,
}

/// Why there's no use in installing the driver.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DriverBlock {
    SecureBoot,
    /// Another kind of computer, or too old a Windows.
    System,
    /// They came with the app and aren't there any more.
    Files,
}

/// Status of optional Windows system components (KMDF L2CAP driver, Spatial/EQ APO, autostart).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct WindowsComponentsStatus {
    /// They came with the app, and can be installed.
    pub kmdf_available: bool,
    pub apo_available: bool,
    pub kmdf_installed: bool,
    pub kmdf_active: bool,
    pub driver: DriverState,
    /// Windows' number for what's wrong with it, when it doesn't start.
    pub driver_problem: u32,
    /// What keeps it from working on this computer.
    pub driver_block: Option<DriverBlock>,
    /// Why it couldn't be installed the last time.
    pub driver_error: String,
    pub apo_installed: bool,
    pub apo_attached: bool,
    pub test_signing_enabled: bool,
    pub autostart_enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedBattery {
    pub level: u8,
    /// When it was last read, even if the level was the same.
    pub ts: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum EqPreset {
    #[default]
    Flat,
    Acoustic,
    BassBoost,
    VocalBoost,
    LateNight,
    StudioReference,
    Custom,
}

impl EqPreset {
    pub fn default_bands_db(self) -> [f32; 5] {
        match self {
            Self::Flat => [0.0, 0.0, 0.0, 0.0, 0.0],
            Self::Acoustic => [2.5, 1.0, 1.5, 2.0, 1.0],
            Self::BassBoost => [5.0, 3.0, 0.0, 0.5, 1.0],
            Self::VocalBoost => [-1.5, 0.5, 3.5, 2.5, 0.5],
            Self::LateNight => [3.0, 1.5, 0.0, -1.5, -2.5],
            Self::StudioReference => [0.5, -0.5, 0.5, 1.0, 0.5],
            Self::Custom => [0.0, 0.0, 0.0, 0.0, 0.0],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EqConfig {
    pub enabled: bool,
    pub preset: EqPreset,
    /// 5-band gain in dB: [60Hz, 230Hz, 910Hz, 3.6kHz, 14kHz], clamped -12.0..=+12.0.
    pub bands_db: [f32; 5],
}

impl Default for EqConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            preset: EqPreset::Flat,
            bands_db: [0.0; 5],
        }
    }
}

/// Two speakers in front, instead of the sound inside the head.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpatialConfig {
    pub enabled: bool,
    /// They stay in place when the head turns.
    pub follow: bool,
}

impl Default for SpatialConfig {
    fn default() -> Self {
        Self { enabled: false, follow: true }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct HeadTrackingImu {
    pub enabled: bool,
    /// Degrees from where the head pointed when it was turned on: to the left, up, leaning left.
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub roll_deg: f32,
    /// How many times it's been measured. None so far if 0.
    pub seq: u32,
    /// They don't have the sensor, or don't offer it to this computer.
    pub missing: bool,
    pub opentrack_enabled: bool,
    pub opentrack_target: String,
    pub timestamp: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub preferred_mac: String,
    #[serde(default = "default_true")]
    pub auto_pause: bool,
    /// Pause what's playing while an app uses the headphones' microphone.
    #[serde(default = "default_true")]
    pub pause_on_mic: bool,
    #[serde(default = "default_true")]
    pub auto_popup: bool,
    #[serde(default = "default_true")]
    pub ble_open_lid_popup: bool,
    /// Connect when the headphones are put on nearby.
    #[serde(default = "default_true")]
    pub connect_on_wear: bool,
    #[serde(default = "default_true")]
    pub notifications: bool,
    /// The window asks GitHub for the latest version.
    #[serde(default = "default_true")]
    pub check_updates: bool,
    /// "dark", "light", or "auto"
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_low_bat")]
    pub low_battery_warn: u8,
    #[serde(default)]
    pub case_battery_cache: HashMap<String, CachedBattery>,
    /// What press and hold switches between, as chosen here for each headphones: they keep it,
    /// but never say it.
    #[serde(default)]
    pub press_modes: HashMap<String, u8>,
    #[serde(default)]
    pub eq: EqConfig,
    #[serde(default)]
    pub spatial: SpatialConfig,
    #[serde(default = "default_opentrack_target")]
    pub opentrack_target: String,
    #[serde(default)]
    pub autostart: bool,
    #[serde(default)]
    pub hotkeys: HotkeyConfig,
}

fn default_true() -> bool {
    true
}
fn default_low_bat() -> u8 {
    20
}
fn default_theme() -> String {
    "auto".to_string()
}
fn default_opentrack_target() -> String {
    "127.0.0.1:4242".to_string()
}

/// Cancellation, transparency and adaptive: how they come.
pub const USUAL_PRESS_MODES: u8 = 0x0E;

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            preferred_mac: String::new(),
            auto_pause: true,
            pause_on_mic: true,
            auto_popup: true,
            ble_open_lid_popup: true,
            connect_on_wear: true,
            notifications: true,
            check_updates: true,
            theme: default_theme(),
            low_battery_warn: 20,
            case_battery_cache: HashMap::new(),
            press_modes: HashMap::new(),
            eq: EqConfig::default(),
            spatial: SpatialConfig::default(),
            opentrack_target: default_opentrack_target(),
            autostart: false,
            hotkeys: HotkeyConfig::default(),
        }
    }
}

/// Weakest signal (dBm) accepted as "next to this computer".
pub const BROADCAST_MIN_RSSI: i16 = -68;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BTDevice {
    pub mac: String,
    pub name: String,
    pub connected: bool,
    pub paired: bool,
    pub trusted: bool,
    pub product_id: String,
    pub vendor_id: String,
    #[serde(default)]
    pub model_name: String,
    #[serde(default)]
    pub asset_key: String,
    #[serde(default)]
    pub form_factor: FormFactor,
    #[serde(default)]
    pub capabilities: DeviceCapabilities,
}

impl BTDevice {
    /// AirPods with the H2 chip can send their microphone while they play in stereo.
    pub fn has_stereo_mic(&self) -> bool {
        let spec = lookup_by_product_id_str(&self.product_id)
            .copied()
            .unwrap_or_else(|| lookup_by_name(&self.name));
        spec.chip == ChipFamily::H2 && spec.name.starts_with("AirPods")
    }

    pub fn hydrate_capabilities(&mut self) {
        let spec: AppleModelSpec = lookup_by_product_id_str(&self.product_id)
            .copied()
            .unwrap_or_else(|| lookup_by_name(&self.name));
        self.model_name = spec.name.to_string();
        self.asset_key = spec.asset_key.to_string();
        self.form_factor = spec.form_factor;
        self.capabilities = spec.capabilities;
        self.capabilities.has_heart_rate = HEART_RATE_MODELS.contains(&spec.product_id);
    }

    /// True for AirPods and Beats, including renamed ones. Apple's vendor id
    /// alone isn't enough: iPhones, keyboards and mice share it.
    pub fn is_supported(&self) -> bool {
        let name = self.name.to_ascii_lowercase();
        lookup_by_product_id_str(&self.product_id).is_some()
            || name.contains("airpods")
            || name.contains("beats")
    }

    /// Whether a nearby broadcast can come from this device.
    ///
    /// Without the headphones' keys (see `proximity`) the owner can't be verified: this only
    /// checks the model and that the signal is close. Someone else's headphones of the same
    /// model, right next to yours, still match.
    pub fn matches_broadcast(&self, ev: &BleProximityEvent) -> bool {
        ev.rssi >= BROADCAST_MIN_RSSI && ev.model_name == self.model_name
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

/// An A2DP codec the sound card offers for these headphones.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodecOption {
    pub profile: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AudioStatus {
    pub card_name: String,
    pub active_profile: String,
    /// Which microphone is chosen. Changes at once, before the system has finished.
    pub mic_on_headphones: bool,
    pub available_profiles: Vec<String>,
    #[serde(default)]
    pub codecs: Vec<CodecOption>,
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
    /// The headphones' microphone can be used without leaving stereo.
    #[serde(default)]
    pub stereo_mic: bool,
}

impl AudioStatus {
    pub fn in_mic_profile(&self) -> bool {
        let p = self.active_profile.to_ascii_lowercase();
        p.contains("headset") || p.contains("hfp") || p.contains("hsp")
    }

    pub fn codec_label(&self) -> String {
        // What the sound card reports beats guessing from the profile name.
        if let Some(c) = self.codecs.iter().find(|c| c.profile == self.active_profile) {
            return c.label.clone();
        }
        let p = self.active_profile.to_ascii_lowercase();
        if p == "a2dp-sink" || p == "aac" {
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BatteryInfo {
    pub level: Option<u8>,
    pub status: u8,
    pub charging: bool,
    pub available: bool,
    #[serde(default)]
    pub cached: bool,
    /// When a cached level was read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen_ts: Option<f64>,
}

impl Default for BatteryInfo {
    fn default() -> Self {
        Self {
            level: None,
            status: BAT_STATUS_UNKNOWN,
            charging: false,
            available: false,
            cached: false,
            seen_ts: None,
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
                ..Self::default()
            };
        }
        let clean = if level <= 100 { Some(level) } else { None };
        let available = clean.is_some() && status != BAT_STATUS_DISCONNECTED;
        Self {
            level: clean,
            status,
            charging: status == BAT_STATUS_CHARGING,
            available,
            ..Self::default()
        }
    }

    /// The same reading, marked as last known rather than live.
    pub fn as_cached(&self, seen_ts: f64) -> Self {
        Self {
            level: self.level,
            cached: true,
            seen_ts: Some(seen_ts),
            ..Self::default()
        }
    }

    pub fn from_ble_nibble(nibble: u8, charging: bool) -> Self {
        Self::from_percent(nibble.saturating_mul(10), charging)
    }

    /// Anything over 100 means unknown.
    pub fn from_percent(level: u8, charging: bool) -> Self {
        if level > 100 {
            return Self::default();
        }
        Self {
            level: Some(level),
            status: if charging {
                BAT_STATUS_CHARGING
            } else {
                BAT_STATUS_DISCHARGING
            },
            charging,
            available: true,
            ..Self::default()
        }
    }

    /// Takes a reading in steps of ten without losing the exact level it agrees with:
    /// a known 74% stays 74% when a broadcast says 70%.
    pub fn refine(&self, coarse: &Self) -> Self {
        match (self.level, coarse.level) {
            (Some(exact), Some(step)) if exact.abs_diff(step) < 10 => Self {
                level: Some(exact),
                ..coarse.clone()
            },
            _ => coarse.clone(),
        }
    }
}

/// The last battery level read from an earbud or the case, and when.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Reading {
    pub info: BatteryInfo,
    pub ts: f64,
}

impl Reading {
    /// How often the time of an unchanged level is worth reporting again.
    const REPORT_SECS: f64 = 60.0;

    /// Takes a new reading. True if there's something new to show.
    pub fn take(&mut self, new: &BatteryInfo, exact: bool, now: f64) -> bool {
        if !new.available {
            return false;
        }
        let info = if exact { new.clone() } else { self.info.refine(new) };
        let changed = info != self.info || now - self.ts >= Self::REPORT_SECS;
        // Between reports the time shown stays put, and so does this one.
        if changed {
            *self = Self { info, ts: now };
        }
        changed
    }

    /// The level as something seen a while ago, if there's one.
    pub fn as_cached(&self) -> Option<BatteryInfo> {
        self.info.level.map(|_| self.info.as_cached(self.ts))
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BleProximityEvent {
    pub address: String,
    pub product_id: u16,
    pub model_name: String,
    pub asset_key: String,
    pub form_factor: FormFactor,
    pub rssi: i16,
    pub left: BatteryInfo,
    pub right: BatteryInfo,
    pub case_bat: BatteryInfo,
    pub lid_open: bool,
    pub lid_counter: u8,
    pub left_in_ear: bool,
    pub right_in_ear: bool,
    pub is_pairing_mode: bool,
    /// Connected to something: this computer, a phone...
    #[serde(default)]
    pub in_use: bool,
    /// How many devices they're connected to, and whether one is in a call or ringing.
    #[serde(default)]
    pub hosts: u8,
    #[serde(default)]
    pub in_call: bool,
    /// One of them is playing music on them.
    #[serde(default)]
    pub plays: bool,
    /// Exact levels, still encrypted. See `unlock`.
    #[serde(skip)]
    pub sealed: Option<[u8; 16]>,
    /// The main earbud, listed first in `sealed`, is the left one.
    #[serde(skip)]
    pub main_is_left: bool,
    /// Already playing here: nothing to connect.
    #[serde(default)]
    pub connected: bool,
    pub timestamp: f64,
}

impl BleProximityEvent {
    /// Puts the exact levels in place of the ones in steps of ten. Says which ones
    /// (left, right, case) are exact now.
    pub fn unlock(&mut self, keys: &ProximityKeys) -> [bool; 3] {
        let Some([main, other, case]) = self.sealed.as_ref().and_then(|s| keys.open(s)) else {
            return [false; 3];
        };
        let (left, right) = if self.main_is_left { (main, other) } else { (other, main) };
        let mut exact = [false; 3];
        for ((rough, new), exact) in [&mut self.left, &mut self.right, &mut self.case_bat]
            .into_iter()
            .zip([left, right, case])
            .zip(&mut exact)
        {
            if new.available {
                *rough = new;
                *exact = true;
            }
        }
        exact
    }

    pub fn is_worn(&self) -> bool {
        self.left_in_ear || self.right_in_ear
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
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
    pub auto_anc_strength: u8,
    pub chime_volume: u8,
    pub conversation_detect: Option<bool>,
    pub adaptive_volume: Option<bool>,
    pub one_bud_anc: Option<bool>,
    pub mic_mode: Option<u8>,
    /// An app is using the stereo microphone.
    pub mic_in_use: bool,
    pub crown_direction: Option<CrownDirection>,
    pub imu: HeadTrackingImu,
    #[serde(default)]
    pub heart: HeartRate,
    #[serde(default)]
    pub sharing: Sharing,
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
            auto_anc_strength: 50,
            chime_volume: 100,
            conversation_detect: None,
            adaptive_volume: None,
            one_bud_anc: None,
            mic_mode: None,
            mic_in_use: false,
            crown_direction: None,
            imu: HeadTrackingImu::default(),
            heart: HeartRate::default(),
            sharing: Sharing::default(),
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

/// What this platform's backend can really do. The UI hides the rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PlatformFeatures {
    /// Noise control and every setting stored in the headphones.
    pub controls: bool,
    /// Connect and disconnect from the app.
    pub connect: bool,
    /// Microphone choice, mute and test.
    pub microphone: bool,
    /// Codec choice and "keep stereo during calls".
    pub codec: bool,
    pub equalizer: bool,
    /// Broadcasts from headphones that aren't connected can be received.
    pub nearby: bool,
    /// `nearby` is off because of a system setting that `EnableLowEnergy` can change.
    pub can_enable_nearby: bool,
    /// Whether the headphones can be shared with an iPhone; missing if it can't be changed here.
    #[serde(default)]
    pub sharing: Option<bool>,
    /// Low battery notifications.
    pub notifications: bool,
    pub beta: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StateSnapshot {
    pub timestamp: f64,
    pub platform: String,
    pub driver_status: DriverStatus,
    #[serde(default)]
    pub features: PlatformFeatures,
    pub config: AppConfig,
    pub devices: Vec<BTDevice>,
    pub active_mac: String,
    pub device: Option<BTDevice>,
    pub audio: AudioStatus,
    pub aap: AAPState,
    pub ble_proximity: Option<BleProximityEvent>,
    pub packet_log: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub windows_components: Option<WindowsComponentsStatus>,
}

/// Unified command enum accepted over Unix IPC, Tauri invoke, and Windows named pipes.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum DaemonCommand {
    GetState,
    Refresh,
    SelectDevice { mac: String },
    Connect { mac: Option<String> },
    Disconnect { mac: Option<String> },
    SetMode { mode: u8 },
    CycleMode,
    /// What press and hold switches between.
    SetPressModes { mask: u8 },
    SetAdaptiveStrength { value: u8 },
    SetChimeVolume { value: u8 },
    SetConversation { enabled: bool },
    SetAdaptiveVolume { enabled: bool },
    SetOneBudAnc { enabled: bool },
    /// Answers with the setting, if the headphones have it.
    GetLoudSounds,
    SetLoudSounds { enabled: bool },
    SetMicMode { mode: u8 },
    SetCrownDirection { direction: CrownDirection },
    RenameDevice { name: String },
    SetHeadTracking { enabled: bool },
    SetHeartRate { enabled: bool },
    SetSharing { enabled: bool },
    PairAgain,
    SetOpenTrack { enabled: bool, target: Option<String> },
    /// Answers with the settings as they end up in the headphones.
    GetTransparency,
    SetTransparency { config: Transparency },
    SetEq { config: EqConfig },
    /// Changes only what it says.
    SetSpatial { enabled: Option<bool>, follow: Option<bool> },
    SetAutoPause { enabled: bool },
    SetPauseOnMic { enabled: bool },
    SetNotifications { enabled: bool },
    SetCheckUpdates { enabled: bool },
    SetAutoPopup { enabled: bool },
    SetBleOpenLidPopup { enabled: bool },
    SetConnectOnWear { enabled: bool },
    /// Turns Bluetooth LE back on in the system settings, asking for the password.
    EnableLowEnergy,
    SetTheme { theme: String },
    SetCodec { profile: String },
    SetDefaultSink,
    SetVolume { value: u8 },
    ToggleMute,
    SetMicTarget { target: String },
    SetMicVolume { value: u8 },
    ToggleMicMute,
    SetAntiHfp { enabled: bool },
    SetAutostart { enabled: bool },
    SetHotkeys { hotkeys: HotkeyConfig },
    InstallWindowsDriver,
    UninstallWindowsDriver,
    InstallWindowsApo,
    UninstallWindowsApo,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn broadcast(model: &str, rssi: i16) -> BleProximityEvent {
        BleProximityEvent {
            address: "5A:11:22:33:44:55".into(),
            product_id: 0x2027,
            model_name: model.into(),
            rssi,
            lid_open: true,
            lid_counter: 1,
            ..Default::default()
        }
    }

    fn device(name: &str, vid: &str, pid: &str) -> BTDevice {
        let mut d = BTDevice {
            name: name.into(),
            vendor_id: vid.into(),
            product_id: pid.into(),
            ..Default::default()
        };
        d.hydrate_capabilities();
        d
    }

    #[test]
    fn ignores_other_peoples_headphones() {
        let mine = device("My buds", "004c", "0x2027");
        assert!(mine.matches_broadcast(&broadcast("AirPods Pro 3", -50)));
        assert!(!mine.matches_broadcast(&broadcast("AirPods Max", -50)));
        assert!(!mine.matches_broadcast(&broadcast("AirPods Pro 3", -85)));
    }

    #[test]
    fn rough_readings_do_not_spoil_exact_ones() {
        let mut r = Reading::default();
        assert!(r.take(&BatteryInfo::from_percent(74, false), true, 0.0));
        // A broadcast that agrees: nothing new, until its time is worth telling.
        let step = BatteryInfo::from_ble_nibble(7, false);
        assert!(!r.take(&step, false, 10.0));
        assert!(r.take(&step, false, 100.0));
        assert_eq!((r.info.level, r.ts), (Some(74), 100.0));
        // It started charging, then moved on.
        assert!(r.take(&BatteryInfo::from_ble_nibble(7, true), false, 101.0));
        assert_eq!((r.info.level, r.info.charging), (Some(74), true));
        assert!(r.take(&BatteryInfo::from_ble_nibble(9, true), false, 102.0));
        assert_eq!(r.info.level, Some(90));
        // Nothing to report is not a reading.
        assert!(!r.take(&BatteryInfo::default(), true, 500.0));
        assert_eq!(r.as_cached().unwrap().seen_ts, Some(102.0));
    }

    #[test]
    fn only_headphones_are_supported() {
        assert!(device("Renamed", "004c", "0x2027").is_supported());
        assert!(device("AirPods de Marta", "", "").is_supported());
        assert!(!device("iPhone", "004c", "0x7a10").is_supported());
        assert!(!device("Magic Keyboard", "004c", "0x0267").is_supported());
    }

    /// Configs written while PodStudio had licences must still load.
    #[test]
    fn loads_config_from_earlier_builds() {
        let cfg: AppConfig = serde_json::from_str(
            r#"{"theme":"light","auto_pause":false,"license_key":"PS2-x","trial_started":1766300000}"#,
        )
        .unwrap();
        assert_eq!(cfg.theme, "light");
        assert!(!cfg.auto_pause);
        assert!(cfg.pause_on_mic);
    }
}
