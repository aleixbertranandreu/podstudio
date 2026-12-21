import { useCallback, useEffect, useRef, useState } from "react";
import {
  BTDevice,
  MODE_ANC,
  MicTestProgress,
  StateSnapshot,
  CommandResult,
} from "../types/podstudio";

declare global {
  interface Window {
    __TAURI_INTERNALS__?: unknown;
  }
}

export const IS_TAURI = typeof window !== "undefined" && Boolean(window.__TAURI_INTERNALS__);

const DEMO_DEVICES: BTDevice[] = [
  {
    mac: "AA:BB:CC:DD:EE:03",
    name: "AirPods Pro",
    connected: true,
    paired: true,
    trusted: true,
    product_id: "0x2027",
    vendor_id: "004c",
    model_name: "AirPods Pro 3",
    asset_key: "airpods_pro",
    form_factor: "in_ear_pro",
    capabilities: {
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
      has_head_gestures: true,
      has_digital_crown: false,
      has_stem_controls: true,
      has_double_tap: false,
      has_custom_transparency: true,
      has_loud_sound_reduction: true,
      requires_off_mode_unlock: true,
    },
  },
  {
    mac: "AA:BB:CC:DD:EE:04",
    name: "AirPods 4",
    connected: false,
    paired: true,
    trusted: true,
    product_id: "0x2019",
    vendor_id: "004c",
    model_name: "AirPods 4",
    asset_key: "airpods_open",
    form_factor: "open_buds",
    capabilities: {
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
      has_head_gestures: true,
      has_digital_crown: false,
      has_stem_controls: true,
      has_double_tap: false,
      has_custom_transparency: false,
      has_loud_sound_reduction: false,
      requires_off_mode_unlock: false,
    },
  },
  {
    mac: "AA:BB:CC:DD:EE:05",
    name: "AirPods Max",
    connected: false,
    paired: true,
    trusted: true,
    product_id: "0x201f",
    vendor_id: "004c",
    model_name: "AirPods Max (USB-C)",
    asset_key: "airpods_max",
    form_factor: "over_ear_max",
    capabilities: {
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
      has_head_gestures: false,
      has_digital_crown: true,
      has_stem_controls: false,
      has_double_tap: false,
      has_custom_transparency: true,
      has_loud_sound_reduction: false,
      requires_off_mode_unlock: false,
    },
  },
  {
    mac: "AA:BB:CC:DD:EE:06",
    name: "Beats Fit Pro",
    connected: false,
    paired: true,
    trusted: true,
    product_id: "0x2012",
    vendor_id: "004c",
    model_name: "Beats Fit Pro",
    asset_key: "beats_inear",
    form_factor: "beats_in_ear",
    capabilities: {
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
      has_head_gestures: false,
      has_digital_crown: false,
      has_stem_controls: true,
      has_double_tap: false,
      has_custom_transparency: false,
      has_loud_sound_reduction: false,
      requires_off_mode_unlock: false,
    },
  },
  {
    mac: "AA:BB:CC:DD:EE:07",
    name: "Beats Studio Pro",
    connected: false,
    paired: true,
    trusted: true,
    product_id: "0x2017",
    vendor_id: "004c",
    model_name: "Beats Studio Pro",
    asset_key: "beats_overear",
    form_factor: "beats_over_ear",
    capabilities: {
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
      has_head_gestures: false,
      has_digital_crown: false,
      has_stem_controls: false,
      has_double_tap: false,
      has_custom_transparency: false,
      has_loud_sound_reduction: false,
      requires_off_mode_unlock: false,
    },
  },
];

const DEMO_BY_FAMILY: Record<string, BTDevice> = {
  airpods: {
    mac: "AA:BB:CC:DD:EE:01",
    name: "AirPods",
    connected: false,
    paired: true,
    trusted: true,
    product_id: "0x200f",
    vendor_id: "004c",
    model_name: "AirPods (2nd generation)",
    asset_key: "airpods",
    form_factor: "open_buds",
    capabilities: {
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
      has_head_gestures: false,
      has_digital_crown: false,
      has_stem_controls: false,
      has_double_tap: true,
      has_custom_transparency: false,
      has_loud_sound_reduction: false,
      requires_off_mode_unlock: false,
    },
  },
  beats_buds: {
    mac: "AA:BB:CC:DD:EE:08",
    name: "Beats Studio Buds +",
    connected: false,
    paired: true,
    trusted: true,
    product_id: "0x2016",
    vendor_id: "004c",
    model_name: "Beats Studio Buds +",
    asset_key: "beats_buds",
    form_factor: "beats_in_ear",
    capabilities: {
      has_anc: true,
      has_transparency: true,
      has_adaptive: false,
      has_conversation_awareness: false,
      has_adaptive_volume: false,
      has_one_bud_anc: false,
      has_ear_detection: false,
      has_case_battery: true,
      single_battery: false,
      has_head_tracking: false,
      has_head_gestures: false,
      has_digital_crown: false,
      has_stem_controls: false,
      has_double_tap: false,
      has_custom_transparency: false,
      has_loud_sound_reduction: false,
      requires_off_mode_unlock: false,
    },
  },
  powerbeats_pro: {
    mac: "AA:BB:CC:DD:EE:09",
    name: "Powerbeats Pro 2",
    connected: false,
    paired: true,
    trusted: true,
    product_id: "0x2028",
    vendor_id: "004c",
    model_name: "Powerbeats Pro 2",
    asset_key: "powerbeats_pro",
    form_factor: "beats_in_ear",
    capabilities: {
      has_anc: true,
      has_transparency: true,
      has_adaptive: true,
      has_conversation_awareness: false,
      has_adaptive_volume: false,
      has_one_bud_anc: true,
      has_ear_detection: true,
      has_case_battery: true,
      single_battery: false,
      has_head_tracking: true,
      has_head_gestures: false,
      has_digital_crown: false,
      has_stem_controls: true,
      has_double_tap: false,
      has_custom_transparency: false,
      has_loud_sound_reduction: false,
      requires_off_mode_unlock: false,
    },
  },
  beats_wired: {
    mac: "AA:BB:CC:DD:EE:0A",
    name: "Beats Flex",
    connected: false,
    paired: true,
    trusted: true,
    product_id: "0x2010",
    vendor_id: "004c",
    model_name: "Beats Flex",
    asset_key: "beats_wired",
    form_factor: "beats_in_ear",
    capabilities: {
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
      has_head_gestures: false,
      has_digital_crown: false,
      has_stem_controls: false,
      has_double_tap: false,
      has_custom_transparency: false,
      has_loud_sound_reduction: false,
      requires_off_mode_unlock: false,
    },
  },
  beats_solo: {
    mac: "AA:BB:CC:DD:EE:0B",
    name: "Beats Solo 4",
    connected: false,
    paired: true,
    trusted: true,
    product_id: "0x2025",
    vendor_id: "004c",
    model_name: "Beats Solo 4",
    asset_key: "beats_solo",
    form_factor: "beats_over_ear",
    capabilities: {
      has_anc: false,
      has_transparency: false,
      has_adaptive: false,
      has_conversation_awareness: false,
      has_adaptive_volume: false,
      has_one_bud_anc: false,
      has_ear_detection: false,
      has_case_battery: false,
      single_battery: true,
      has_head_tracking: true,
      has_head_gestures: false,
      has_digital_crown: false,
      has_stem_controls: false,
      has_double_tap: false,
      has_custom_transparency: false,
      has_loud_sound_reduction: false,
      requires_off_mode_unlock: false,
    },
  },
};

const FAMILY_ALIASES: Record<string, string> = {
  beats_fit: "beats_inear",
  beats_studio: "beats_overear",
};

const PRO_FEATURE_IDS = [
  "windows_kmdf_aap_driver",
  "head_tracking_imu",
  "open_track_bridge",
  "custom_eq_studio",
  "custom_transparency",
  "auto_updater",
];

export function makeDemoSnapshot(
  theme: "dark" | "light" | "auto" = "dark",
  assetKey?: string | null
): StateSnapshot {
  const lookup = (assetKey && FAMILY_ALIASES[assetKey]) || assetKey;
  const extra = lookup ? DEMO_BY_FAMILY[lookup] : undefined;
  const pool = extra ? [...DEMO_DEVICES, extra] : DEMO_DEVICES;
  const activeBase =
    (lookup && pool.find((d) => d.asset_key === lookup)) || DEMO_DEVICES[0];
  const devices = pool.map((d) => ({ ...d, connected: d.mac === activeBase.mac }));
  const active = devices.find((d) => d.mac === activeBase.mac) || devices[0];
  return {
    timestamp: Date.now() / 1000,
    platform: "linux",
    driver_status: "native_linux_l2cap",
    entitlements: {
      tier: "pro",
      trial_days_left: null,
      trial_expired: false,
      licensed_to: "Demo",
      license_error: null,
      preview_unlocked: false,
      features: [...PRO_FEATURE_IDS],
    },
    config: {
      preferred_mac: active.mac,
      auto_pause: true,
      auto_popup: true,
      ble_open_lid_popup: true,
      notifications: true,
      theme,
      low_battery_warn: 20,
      eq: {
        enabled: true,
        preset: "studio_reference",
        bands_db: [0.5, -0.5, 0.5, 1.0, 0.5],
      },
      opentrack_target: "127.0.0.1:4242",
      license_key: "",
    },
    devices,
    active_mac: active.mac,
    device: active,
    audio: {
      card_name: "bluez_card.AA_BB_CC_DD_EE_03",
      active_profile: "a2dp-sink",
      available_profiles: ["a2dp-sink", "a2dp-sink-sbc_xq", "headset-head-unit"],
      sink_name: "bluez_output.AA_BB_CC_DD_EE_03.1",
      is_default_sink: true,
      volume_pct: 68,
      muted: false,
      source_name: "",
      default_source: "internal_mic",
      is_default_source: false,
      mic_volume_pct: 84,
      mic_muted: false,
      laptop_source_name: "internal_mic",
      autoswitch_headset: false,
    },
    aap: {
      aap_connected: true,
      last_error: "",
      left: { level: 94, status: 2, charging: false, available: true },
      right: { level: 96, status: 2, charging: false, available: true },
      case: { level: 82, status: 1, charging: true, available: true },
      primary_ear: 0,
      secondary_ear: 0,
      ear_data_received: true,
      listening_mode: MODE_ANC,
      listening_mode_configs: 0x0e,
      auto_anc_strength: 62,
      chime_volume: 80,
      conversation_detect: false,
      adaptive_volume: true,
      one_bud_anc: false,
      loud_sound_reduction: true,
      head_gestures: true,
      mic_mode: 0,
      stem_left: "noise_control",
      stem_right: "noise_control",
      crown_direction: "front_to_back",
      custom_transparency: {
        enabled: false,
        amplification: 0.52,
        balance: 0.0,
        tone: 0.1,
        ambient_noise_reduction: 0.28,
        conversation_boost: true,
      },
      imu: {
        enabled: false,
        yaw_deg: 0,
        pitch_deg: 0,
        roll_deg: 0,
        accel_x: 0,
        accel_y: 0,
        accel_z: 1,
        seq: 0,
        opentrack_enabled: false,
        opentrack_target: "127.0.0.1:4242",
        timestamp: Date.now() / 1000,
      },
      speaking_detected: false,
      firmware: "91.343104600400000.29",
      model_number: "A3064",
      serial: "H00X0Y0ZAA",
      device_name: "AirPods Pro",
      last_update_ts: Date.now() / 1000,
    },
    ble_proximity: null,
    packet_log: [
      "TX 00 00 04 00 01 00 02 00 00 00 00 00 00 00 00 00",
      "TX 04 00 04 00 4d 00 ff 00 00 00 00 00 00 00",
      "TX 04 00 04 00 0f 00 ff ff ff ff",
      "TX 04 00 04 00 09 00 34 01 00 00 00",
      "RX 04 00 04 00 04 00 03 04 01 5e 02 01 02 01 60 02 01 08 01 52 01 01",
      "RX 04 00 04 00 06 00 00 00",
      "RX 04 00 04 00 09 00 0d 02 00 00 00",
    ],
  };
}

/**
 * Browser demo knobs, for design review and screenshots:
 * ?connected=0 · ?tier=free|trial|expired · ?platform=windows · ?driver=ble
 */
function applyDemoParams(snap: StateSnapshot, params: URLSearchParams | null): StateSnapshot {
  if (!params) return snap;
  if (params.get("connected") === "0" && snap.device) {
    snap.device = { ...snap.device, connected: false };
    snap.devices = snap.devices.map((d) => ({ ...d, connected: false }));
    snap.aap = { ...snap.aap, aap_connected: false };
  }
  const tier = params.get("tier");
  if (tier === "free" || tier === "expired") {
    snap.entitlements = {
      ...snap.entitlements,
      tier: "free",
      licensed_to: null,
      trial_expired: tier === "expired",
      features: [],
    };
    snap.config = { ...snap.config, license_key: "" };
  } else if (tier === "trial") {
    snap.entitlements = { ...snap.entitlements, tier: "trial", licensed_to: null, trial_days_left: 23 };
    snap.config = { ...snap.config, license_key: "" };
  }
  if (params.get("platform") === "windows") {
    snap.platform = "windows";
    snap.driver_status = params.get("driver") === "ble" ? "windows_ble_only" : "windows_kmdf_active";
  }
  if (params.get("other_output") === "1") {
    snap.audio = { ...snap.audio, is_default_sink: false };
  }
  return snap;
}

export function usePodStudio() {
  const urlParams =
    typeof window !== "undefined" ? new URLSearchParams(window.location.search) : null;
  const themeParam = urlParams?.get("theme") as "dark" | "light" | "auto" | null;
  const deviceParam = urlParams?.get("device");
  const [snapshot, setSnapshot] = useState<StateSnapshot>(() =>
    applyDemoParams(makeDemoSnapshot(themeParam || "dark", deviceParam), urlParams)
  );
  const [micTest, setMicTest] = useState<MicTestProgress>({
    phase: "idle",
    level: 0,
    progress: 0,
    message: "",
  });
  const [notice, setNotice] = useState<string>("");
  const imuSimRef = useRef<number | null>(null);

  useEffect(() => {
    if (!IS_TAURI) return;
    let unlistenState: (() => void) | undefined;
    let unlistenMic: (() => void) | undefined;

    (async () => {
      const { invoke } = await import("@tauri-apps/api/core");
      const { listen } = await import("@tauri-apps/api/event");
      try {
        const snap = await invoke<StateSnapshot>("get_state");
        if (snap) setSnapshot(snap);
      } catch {
        // Keep initial state until event arrives
      }
      unlistenState = await listen<StateSnapshot>("podstudio://state", (ev) => {
        setSnapshot(ev.payload);
      });
      unlistenMic = await listen<MicTestProgress>("podstudio://mic-test", (ev) => {
        setMicTest(ev.payload);
      });
    })();

    return () => {
      unlistenState?.();
      unlistenMic?.();
    };
  }, []);

  // In browser demo mode, animate live IMU head-tracking smoothly when enabled
  useEffect(() => {
    if (IS_TAURI || !snapshot.aap.imu.enabled) {
      if (imuSimRef.current) cancelAnimationFrame(imuSimRef.current);
      return;
    }
    const start = performance.now();
    const tick = (now: number) => {
      const t = (now - start) / 1000;
      setSnapshot((prev) => ({
        ...prev,
        aap: {
          ...prev.aap,
          imu: {
            ...prev.aap.imu,
            yaw_deg: Math.sin(t * 1.1) * 28,
            pitch_deg: Math.sin(t * 0.75) * 14,
            roll_deg: Math.cos(t * 0.9) * 11,
            seq: prev.aap.imu.seq + 1,
          },
        },
      }));
      imuSimRef.current = requestAnimationFrame(tick);
    };
    imuSimRef.current = requestAnimationFrame(tick);
    return () => {
      if (imuSimRef.current) cancelAnimationFrame(imuSimRef.current);
    };
  }, [snapshot.aap.imu.enabled]);

  /**
   * Runs a command. Errors and messages show as a notice unless `quiet`
   * (for callers that show the result themselves).
   */
  const dispatch = useCallback(async (cmd: Record<string, unknown>, opts?: { quiet?: boolean }): Promise<CommandResult> => {
    if (IS_TAURI) {
      const { invoke } = await import("@tauri-apps/api/core");
      try {
        const res = await invoke<CommandResult & { state?: StateSnapshot }>("dispatch_command", { cmd });
        if (res?.state) setSnapshot(res.state);
        if (!opts?.quiet) {
          if (res?.error) setNotice(res.error);
          else if (res?.message) setNotice(res.message);
        }
        return { ok: Boolean(res?.ok), message: res?.message, error: res?.error };
      } catch (e) {
        if (!opts?.quiet) setNotice(String(e));
        return { ok: false, error: String(e) };
      }
    }

    if (cmd.action === "set_license_key") {
      const key = String(cmd.key || "").replace(/\s+/g, "");
      if (key && !(key.startsWith("PS2-") && key.includes(".") && key.length > 60)) {
        return { ok: false, error: "That doesn't look like a PodStudio license key." };
      }
    }

    // Browser Demo Mode instant state reducer
    setSnapshot((prev) => {
      const next = structuredClone(prev);
      const act = cmd.action as string;
      switch (act) {
        case "select_device": {
          const mac = String(cmd.mac);
          next.devices = next.devices.map((d) => ({ ...d, connected: d.mac === mac }));
          const chosen = next.devices.find((d) => d.mac === mac) || next.devices[0];
          next.device = chosen;
          next.active_mac = chosen.mac;
          next.aap.device_name = chosen.name;
          if (!chosen.capabilities.has_adaptive && next.aap.listening_mode === 4) {
            next.aap.listening_mode = 2;
          }
          break;
        }
        case "connect":
          if (next.device) next.device.connected = true;
          next.aap.aap_connected = true;
          break;
        case "disconnect":
          if (next.device) next.device.connected = false;
          next.aap.aap_connected = false;
          break;
        case "set_mode":
          next.aap.listening_mode = Number(cmd.mode);
          break;
        case "set_adaptive_strength":
          next.aap.auto_anc_strength = Number(cmd.value);
          break;
        case "set_volume":
          next.audio.volume_pct = Number(cmd.value);
          next.audio.muted = false;
          break;
        case "toggle_mute":
          next.audio.muted = !next.audio.muted;
          break;
        case "set_mic_target":
          next.audio.active_profile =
            cmd.target === "airpods" ? "headset-head-unit" : "a2dp-sink";
          break;
        case "toggle_mic_mute":
          next.audio.mic_muted = !next.audio.mic_muted;
          break;
        case "set_theme":
          next.config.theme = cmd.theme as "dark" | "light" | "auto";
          break;
        case "set_codec":
          next.audio.active_profile = String(cmd.profile);
          break;
        case "set_anti_hfp":
          next.audio.autoswitch_headset = !cmd.enabled;
          break;
        case "set_auto_pause":
          next.config.auto_pause = Boolean(cmd.enabled);
          break;
        case "set_ble_open_lid_popup":
          next.config.ble_open_lid_popup = Boolean(cmd.enabled);
          break;
        case "set_notifications":
          next.config.notifications = Boolean(cmd.enabled);
          break;
        case "set_conversation":
          next.aap.conversation_detect = Boolean(cmd.enabled);
          break;
        case "set_adaptive_volume":
          next.aap.adaptive_volume = Boolean(cmd.enabled);
          break;
        case "set_one_bud_anc":
          next.aap.one_bud_anc = Boolean(cmd.enabled);
          break;
        case "set_loud_sound_reduction":
          next.aap.loud_sound_reduction = Boolean(cmd.enabled);
          break;
        case "set_head_gestures":
          next.aap.head_gestures = Boolean(cmd.enabled);
          break;
        case "set_mic_mode":
          next.aap.mic_mode = Number(cmd.mode);
          break;
        case "set_chime_volume":
          next.aap.chime_volume = Number(cmd.value);
          break;
        case "set_mode_configs":
          next.aap.listening_mode_configs = Number(cmd.mask);
          break;
        case "set_stem_action":
          if (cmd.side === "right") next.aap.stem_right = cmd.stem_action as any;
          else next.aap.stem_left = cmd.stem_action as any;
          break;
        case "set_crown_direction":
          next.aap.crown_direction = cmd.direction as any;
          break;
        case "rename_device":
          if (next.device) next.device.name = String(cmd.name);
          next.aap.device_name = String(cmd.name);
          setNotice(`Renamed on-chip → ${cmd.name}`);
          break;
        case "set_head_tracking":
          next.aap.imu.enabled = Boolean(cmd.enabled);
          break;
        case "set_open_track":
          next.aap.imu.opentrack_enabled = Boolean(cmd.enabled);
          if (cmd.target) next.aap.imu.opentrack_target = String(cmd.target);
          break;
        case "set_custom_transparency":
          next.aap.custom_transparency = cmd.config as any;
          break;
        case "set_eq":
          next.config.eq = cmd.config as any;
          break;
        case "play_find_my_chime":
          setNotice(`Playing locate chime (${cmd.side})…`);
          break;
        case "set_license_key": {
          const k = String(cmd.key || "").replace(/\s+/g, "");
          next.config.license_key = k;
          next.entitlements.tier = k ? "pro" : prev.entitlements.trial_expired ? "free" : "trial";
          next.entitlements.licensed_to = k ? "Demo buyer" : null;
          next.entitlements.trial_days_left = k ? null : 23;
          next.entitlements.features = next.entitlements.tier === "free" ? [] : [...PRO_FEATURE_IDS];
          break;
        }
      }
      return next;
    });
    return { ok: true, message: cmd.action === "set_license_key" && cmd.key ? "PodStudio Pro is now active. Thanks, Demo!" : undefined };
  }, []);

  const runMicTest = useCallback(async () => {
    if (IS_TAURI) {
      const { invoke } = await import("@tauri-apps/api/core");
      try {
        await invoke("run_mic_test");
      } catch (e) {
        setMicTest({ phase: "error", level: 0, progress: 0, message: String(e) });
      }
      return;
    }

    // Smooth demo simulation of 3s Mic Test
    let step = 0;
    const totalSteps = 30;
    const iv = window.setInterval(() => {
      step += 1;
      if (step <= totalSteps) {
        setMicTest({
          phase: "recording",
          level: Math.min(0.95, 0.25 + Math.abs(Math.sin(step * 0.65)) * 0.62),
          progress: step / totalSteps,
          message: "Recording 3s…",
        });
      } else if (step <= totalSteps + 18) {
        setMicTest({
          phase: "playing",
          level: 0.12 + Math.abs(Math.cos(step * 0.8)) * 0.35,
          progress: 1,
          message: "Playing back…",
        });
      } else {
        window.clearInterval(iv);
        setMicTest({ phase: "idle", level: 0, progress: 0, message: "" });
      }
    }, 85);
  }, []);

  const toggleOpenLidPreview = useCallback(async () => {
    if (IS_TAURI) {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("show_open_lid_popup");
    }
  }, []);

  // Auto-clear transient notices
  useEffect(() => {
    if (!notice) return;
    const t = window.setTimeout(() => setNotice(""), 3600);
    return () => window.clearTimeout(t);
  }, [notice]);

  return {
    snapshot,
    micTest,
    notice,
    dispatch,
    runMicTest,
    toggleOpenLidPreview,
  };
}
