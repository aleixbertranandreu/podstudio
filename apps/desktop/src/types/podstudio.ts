export type FormFactor =
  | "in_ear_pro"
  | "open_buds"
  | "over_ear_max"
  | "beats_in_ear"
  | "beats_over_ear";

export type DriverStatus =
  | "native_linux_l2cap"
  | "windows_kmdf_active"
  | "windows_ble_only"
  | "unavailable";

/** Shortcuts such as `Ctrl+Alt+P`. Empty when there's none. */
export interface HotkeyConfig {
  toggle_popover: string;
  cycle_mode: string;
}

/** The optional parts that go inside Windows: a driver and a sound component. */
export interface WindowsComponentsStatus {
  /** They came with the app, and can be installed. */
  kmdf_available: boolean;
  apo_available: boolean;
  kmdf_installed: boolean;
  kmdf_active: boolean;
  driver: "missing" | "copied" | "restart" | "stopped" | "working";
  /** Windows' number for what's wrong with it, when it's stopped. */
  driver_problem: number;
  /** Why there's no use in installing it here. */
  driver_block: "secure_boot" | "system" | "files" | null;
  /** Why it couldn't be installed the last time, in Windows' words. */
  driver_error: string;
  apo_installed: boolean;
  apo_attached: boolean;
  test_signing_enabled: boolean;
  autostart_enabled: boolean;
}

export type CrownDirection = "front_to_back" | "back_to_front";

export type EqPreset =
  | "flat"
  | "acoustic"
  | "bass_boost"
  | "vocal_boost"
  | "late_night"
  | "studio_reference"
  | "custom";

export interface DeviceCapabilities {
  has_anc: boolean;
  has_transparency: boolean;
  has_adaptive: boolean;
  has_conversation_awareness: boolean;
  has_adaptive_volume: boolean;
  has_one_bud_anc: boolean;
  has_ear_detection: boolean;
  has_case_battery: boolean;
  single_battery: boolean;
  has_head_tracking: boolean;
  has_heart_rate: boolean;
  has_digital_crown: boolean;
  has_stem_controls: boolean;
  has_double_tap: boolean;
  has_custom_transparency: boolean;
  has_loud_sound_reduction: boolean;
  requires_off_mode_unlock: boolean;
}

export interface BatteryInfo {
  level: number | null;
  status: number;
  charging: boolean;
  available: boolean;
  cached?: boolean;
  /** When a cached level was read, in seconds. */
  seen_ts?: number;
}

export interface HeartRate {
  status: "off" | "measuring" | "live" | "not_worn" | "no_reading" | "in_use" | "unavailable";
  bpm: number | null;
  low: number | null;
  high: number | null;
  average: number | null;
  /** One value every ten seconds, oldest first; null where nothing was measured. */
  history: (number | null)[];
}

export interface Sharing {
  /** How many other devices the headphones are connected to. */
  others: number;
  /** Another device is playing on them, or in a call. */
  busy: boolean;
  call: boolean;
  /** One of them takes turns with this one, as an iPhone does. */
  in_turns?: boolean;
  lost: number;
}

export interface HeadTrackingImu {
  enabled: boolean;
  yaw_deg: number;
  pitch_deg: number;
  roll_deg: number;
  seq: number;
  /** They don't have the sensor, or don't offer it to this computer. */
  missing?: boolean;
  opentrack_enabled: boolean;
  opentrack_target: string;
  timestamp: number;
}

export interface TransparencyEar {
  /** From -1 to 1. */
  amplification: number;
  /** From -1, darker, to 1, brighter. */
  tone: number;
  conversation_boost: boolean;
  /** From 0 to 1. */
  noise_reduction: number;
}

export interface Transparency {
  enabled: boolean;
  left: TransparencyEar;
  right: TransparencyEar;
}

/** Two speakers in front of you. With `follow`, they stay in place when the head turns. */
export interface SpatialConfig {
  enabled: boolean;
  follow: boolean;
}

export interface EqConfig {
  enabled: boolean;
  preset: EqPreset;
  bands_db: [number, number, number, number, number];
}

export interface BTDevice {
  mac: string;
  name: string;
  connected: boolean;
  paired: boolean;
  trusted: boolean;
  product_id: string;
  vendor_id: string;
  model_name: string;
  asset_key: string;
  form_factor: FormFactor;
  capabilities: DeviceCapabilities;
}

export interface AudioStatus {
  card_name: string;
  active_profile: string;
  mic_on_headphones: boolean;
  available_profiles: string[];
  codecs: { profile: string; label: string }[];
  sink_name: string;
  is_default_sink: boolean;
  volume_pct: number;
  muted: boolean;
  source_name: string;
  default_source: string;
  is_default_source: boolean;
  mic_volume_pct: number;
  mic_muted: boolean;
  laptop_source_name: string;
  /** The headphones' microphone works without leaving stereo. */
  stereo_mic: boolean;
  autoswitch_headset: boolean;
}

export interface AAPState {
  aap_connected: boolean;
  last_error: string;
  left: BatteryInfo;
  right: BatteryInfo;
  case: BatteryInfo;
  primary_ear: number;
  secondary_ear: number;
  ear_data_received: boolean;
  listening_mode: number | null;
  auto_anc_strength: number;
  chime_volume: number;
  conversation_detect: boolean | null;
  adaptive_volume: boolean | null;
  one_bud_anc: boolean | null;
  mic_mode: number | null;
  /** Null until the headphones say they have it. */
  crown_direction: CrownDirection | null;
  imu: HeadTrackingImu;
  heart: HeartRate;
  sharing: Sharing;
  speaking_detected: boolean;
  firmware: string;
  model_number: string;
  serial: string;
  device_name: string;
  last_update_ts: number;
}

export interface BleProximityEvent {
  address: string;
  product_id: number;
  model_name: string;
  asset_key: string;
  form_factor: FormFactor;
  rssi: number;
  left: BatteryInfo;
  right: BatteryInfo;
  case_bat: BatteryInfo;
  lid_open: boolean;
  lid_counter: number;
  left_in_ear: boolean;
  right_in_ear: boolean;
  is_pairing_mode: boolean;
  connected: boolean;
  timestamp: number;
}

/** What this platform's backend can do. The UI hides the rest. */
export interface PlatformFeatures {
  nearby: boolean;
  /** `nearby` is off because of a system setting the app can change. */
  can_enable_nearby: boolean;
  /** Whether the headphones can be shared with an iPhone; null if it can't be changed here. */
  sharing: boolean | null;
  controls: boolean;
  connect: boolean;
  microphone: boolean;
  codec: boolean;
  equalizer: boolean;
  notifications: boolean;
  beta: boolean;
}

/** Reply to `dispatch_command`. */
export interface CommandResult {
  /** The answer to `get_transparency` and `set_transparency`. */
  transparency?: Transparency;
  /** The answer to `get_loud_sounds` and `set_loud_sounds`. */
  loud_sounds?: boolean;
  ok: boolean;
  /** Why it failed; see `errorText` in lib/i18n. */
  code?: string;
}

export interface AppConfig {
  preferred_mac: string;
  auto_pause: boolean;
  pause_on_mic: boolean;
  auto_popup: boolean;
  ble_open_lid_popup: boolean;
  connect_on_wear: boolean;
  notifications: boolean;
  /** Asks GitHub for the latest version when the window opens. */
  check_updates: boolean;
  theme: "dark" | "light" | "auto";
  low_battery_warn: number;
  /** What press and hold switches between, by address, if it was chosen here. */
  press_modes?: Record<string, number>;
  eq: EqConfig;
  spatial: SpatialConfig;
  opentrack_target: string;
  autostart?: boolean;
  hotkeys?: HotkeyConfig;
}

export interface StateSnapshot {
  timestamp: number;
  platform: string;
  driver_status: DriverStatus;
  features: PlatformFeatures;
  config: AppConfig;
  devices: BTDevice[];
  active_mac: string;
  device: BTDevice | null;
  audio: AudioStatus;
  aap: AAPState;
  ble_proximity: BleProximityEvent | null;
  packet_log: string[];
  windows_components?: WindowsComponentsStatus | null;
}

export interface MicTestProgress {
  phase: "idle" | "recording" | "playing" | "done" | "error";
  level: number;
  progress: number;
}

export const MODE_OFF = 1;
export const MODE_ANC = 2;
export const MODE_TRANSPARENCY = 3;
export const MODE_ADAPTIVE = 4;
