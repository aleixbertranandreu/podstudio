import { useCallback, useEffect, useRef, useState } from "react";
import { errorText } from "../lib/i18n";
import {
  BatteryInfo,
  BTDevice,
  HeartRate,
  MODE_ANC,
  MicTestProgress,
  StateSnapshot,
  Transparency,
  CommandResult,
} from "../types/podstudio";

declare global {
  interface Window {
    __TAURI_INTERNALS__?: unknown;
  }
}

export const IS_TAURI = typeof window !== "undefined" && Boolean(window.__TAURI_INTERNALS__);

const HEART_OFF: HeartRate = {
  status: "off",
  bpm: null,
  low: null,
  high: null,
  average: null,
  history: [],
};

const DEMO_EAR = { amplification: 0.35, tone: 0.1, conversation_boost: true, noise_reduction: 0.3 };
let demoTransparency: Transparency = { enabled: true, left: DEMO_EAR, right: DEMO_EAR };

let demoLoudSounds = true;

/** A made-up half hour for the browser demo: rest, a walk, and rest again. */
function demoHeart(seconds: number): HeartRate {
  const at = (s: number) =>
    Math.round(66 + 32 * Math.exp(-(((s + 700) / 260) ** 2)) + 3 * Math.sin(s / 47) + 2 * Math.sin(s / 13));
  const history = Array.from({ length: 180 }, (_, i) => at(seconds - (179 - i) * 10));
  return {
    status: "live",
    bpm: at(seconds),
    low: Math.min(...history),
    high: Math.max(...history),
    average: Math.round(history.reduce((a, b) => a + b) / history.length),
    history,
  };
}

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
      has_heart_rate: true,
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
      has_heart_rate: false,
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
      has_heart_rate: false,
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
      has_heart_rate: false,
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
      has_heart_rate: false,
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
      has_heart_rate: false,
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
      has_heart_rate: false,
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
      has_heart_rate: false,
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
      has_heart_rate: false,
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
      has_heart_rate: false,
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
    features: {
      nearby: true,
      can_enable_nearby: false,
      sharing: false,
      controls: true,
      connect: true,
      microphone: true,
      codec: true,
      equalizer: true,
      notifications: true,
      beta: false,
    },
    config: {
      preferred_mac: active.mac,
      auto_pause: true,
      pause_on_mic: true,
      auto_popup: true,
      ble_open_lid_popup: true,
      connect_on_wear: true,
      notifications: true,
      check_updates: true,
      theme,
      low_battery_warn: 20,
      eq: {
        enabled: true,
        preset: "studio_reference",
        bands_db: [0.5, -0.5, 0.5, 1.0, 0.5],
      },
      spatial: { enabled: false, follow: true },
      opentrack_target: "127.0.0.1:4242",
    },
    devices,
    active_mac: active.mac,
    device: active,
    audio: {
      card_name: "bluez_card.AA_BB_CC_DD_EE_03",
      active_profile: "a2dp-sink",
      mic_on_headphones: false,
      available_profiles: ["a2dp-sink", "a2dp-sink-sbc", "a2dp-sink-sbc_xq", "headset-head-unit"],
      codecs: [
        { profile: "a2dp-sink", label: "AAC" },
        { profile: "a2dp-sink-sbc", label: "SBC" },
        { profile: "a2dp-sink-sbc_xq", label: "SBC-XQ" },
      ],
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
      stereo_mic: true,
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
      auto_anc_strength: 62,
      chime_volume: 80,
      conversation_detect: false,
      adaptive_volume: true,
      one_bud_anc: false,
      mic_mode: 0,
      crown_direction: active.capabilities.has_digital_crown ? "front_to_back" : null,
      imu: {
        enabled: false,
        yaw_deg: 0,
        pitch_deg: 0,
        roll_deg: 0,
        seq: 0,
        opentrack_enabled: false,
        opentrack_target: "127.0.0.1:4242",
        timestamp: Date.now() / 1000,
      },
      heart: HEART_OFF,
      sharing: { others: 0, busy: false, call: false, lost: 0 },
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

/** What the app shows until the backend answers: nothing made up. */
function emptySnapshot(): StateSnapshot {
  const demo = makeDemoSnapshot("auto");
  const none = { level: null, status: 0, charging: false, available: false };
  return {
    ...demo,
    // Asks nobody until it knows what the user chose.
    config: { ...demo.config, check_updates: false },
    devices: [],
    device: null,
    active_mac: "",
    aap: { ...demo.aap, aap_connected: false, left: none, right: none, case: none },
    packet_log: [],
  };
}

/**
 * Browser demo knobs, for design review and screenshots:
 * ?connected=0 · ?devices=0 · ?link=opening|failed · ?platform=windows (&parts=1 with the driver
 * and the sound component, &parts=none for the installers that don't bring them) ·
 * ?le=off · ?sharing=1 · ?other_output=1 · ?mic=headphones · ?mode=1..4 · ?lang=en|es|ca
 */
function applyDemoParams(snap: StateSnapshot, params: URLSearchParams | null): StateSnapshot {
  if (!params) return snap;
  if (params.get("devices") === "0") {
    snap.devices = [];
    snap.device = null;
  }
  if (params.get("connected") === "0" && snap.device) {
    snap.device = { ...snap.device, connected: false };
    snap.devices = snap.devices.map((d) => ({ ...d, connected: false }));
    const last = (b: BatteryInfo) => ({
      ...b,
      available: false,
      charging: false,
      cached: true,
      seen_ts: Date.now() / 1000 - 3 * 3600,
    });
    const { left, right, case: box } = snap.aap;
    snap.aap = {
      ...snap.aap,
      aap_connected: false,
      left: last(left),
      right: last(right),
      case: last(box),
    };
  }
  if (params.get("le") === "off") {
    snap.features = { ...snap.features, nearby: false, can_enable_nearby: true };
    snap.aap.case = {
      ...snap.aap.case,
      level: 11,
      charging: false,
      available: false,
      cached: true,
      seen_ts: Date.now() / 1000 - 3 * 86400,
    };
  }
  const link = params.get("link");
  if (link) {
    snap.aap = {
      ...snap.aap,
      aap_connected: false,
      last_error: link === "failed" ? "Connection refused (os error 111)" : "",
    };
  }
  if (params.get("platform") === "windows") {
    snap.platform = "windows";
    const [all, none] = ["1", "none"].map((parts) => params.get("parts") === parts);
    snap.driver_status = all ? "windows_kmdf_active" : "windows_ble_only";
    snap.features = {
      ...snap.features,
      sharing: null,
      controls: all,
      codec: false,
      equalizer: all,
      beta: true,
    };
    snap.config.hotkeys = { toggle_popover: "Ctrl+Alt+P", cycle_mode: "" };
    snap.windows_components = {
      kmdf_available: !none,
      driver: all ? "working" : ((params.get("driver") as never) ?? "missing"),
      driver_problem: params.get("driver") === "stopped" ? 52 : 0,
      driver_block: (params.get("block") as never) ?? null,
      driver_error: params.get("error") ?? "",
      // Not in the package until it has proven itself.
      apo_available: all,
      kmdf_installed: all || params.has("driver"),
      kmdf_active: all,
      apo_installed: all,
      apo_attached: all,
      test_signing_enabled: all,
      autostart_enabled: true,
    };
    snap.audio = {
      ...snap.audio,
      card_name: "",
      active_profile: "a2dp",
      available_profiles: [],
      codecs: [],
      stereo_mic: false,
    };
    snap.aap = { ...snap.aap, aap_connected: all };
  }
  if (params.get("sharing") === "1") {
    snap.features = { ...snap.features, sharing: true };
    snap.aap.sharing = { ...snap.aap.sharing, others: 1 };
  }
  if (params.get("mic") === "headphones") snap.audio.mic_on_headphones = true;
  if (params.get("mode")) snap.aap.listening_mode = Number(params.get("mode"));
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
    IS_TAURI
      ? emptySnapshot()
      : applyDemoParams(makeDemoSnapshot(themeParam || "dark", deviceParam), urlParams)
  );
  const [micTest, setMicTest] = useState<MicTestProgress>({
    phase: "idle",
    level: 0,
    progress: 0,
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
      // Shown from now on, so it never appears empty.
      await invoke("window_ready").catch(() => {});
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

  // The same for the heart rate.
  const measuring = snapshot.aap.heart.status !== "off";
  useEffect(() => {
    if (IS_TAURI || !measuring) return;
    const start = performance.now();
    const id = setInterval(() => {
      const heart = demoHeart((performance.now() - start) / 1000);
      setSnapshot((prev) =>
        prev.aap.heart.status === "off" ? prev : { ...prev, aap: { ...prev.aap, heart } }
      );
    }, 1000);
    return () => clearInterval(id);
  }, [measuring]);

  /** Runs a command. Failures show as a notice unless `quiet`. */
  const dispatch = useCallback(async (cmd: Record<string, unknown>, opts?: { quiet?: boolean }): Promise<CommandResult> => {
    if (IS_TAURI) {
      let res: CommandResult & { state?: StateSnapshot };
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        res = await invoke("dispatch_command", { cmd });
      } catch {
        res = { ok: false };
      }
      if (res.state) setSnapshot(res.state);
      if (!res.ok && !opts?.quiet) setNotice(errorText(res.code));
      return { ok: res.ok, code: res.code, transparency: res.transparency, loud_sounds: res.loud_sounds };
    }

    if (cmd.action === "get_transparency") return { ok: true, transparency: demoTransparency };
    if (cmd.action === "set_transparency") {
      demoTransparency = cmd.config as Transparency;
      return { ok: true, transparency: demoTransparency };
    }

    if (cmd.action === "get_loud_sounds") return { ok: true, loud_sounds: demoLoudSounds };
    if (cmd.action === "set_loud_sounds") {
      demoLoudSounds = Boolean(cmd.enabled);
      return { ok: true, loud_sounds: demoLoudSounds };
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
          next.audio.mic_on_headphones = cmd.target === "airpods";
          break;
        case "toggle_mic_mute":
          next.audio.mic_muted = !next.audio.mic_muted;
          break;
        case "set_autostart":
          if (next.windows_components) next.windows_components.autostart_enabled = Boolean(cmd.enabled);
          break;
        case "set_hotkeys":
          next.config.hotkeys = cmd.hotkeys as StateSnapshot["config"]["hotkeys"];
          break;
        case "install_windows_driver":
        case "uninstall_windows_driver":
          if (next.windows_components) {
            const there = act === "install_windows_driver";
            next.windows_components.kmdf_installed = there;
            next.windows_components.kmdf_active = false;
            next.windows_components.driver = there ? "restart" : "missing";
            next.features.controls = false;
            next.aap.aap_connected = false;
          }
          break;
        case "install_windows_apo":
        case "uninstall_windows_apo":
          if (next.windows_components) {
            const there = act === "install_windows_apo";
            next.windows_components.apo_installed = there;
            next.windows_components.apo_attached = there;
            next.features.equalizer = there;
          }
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
        case "set_pause_on_mic":
          next.config.pause_on_mic = Boolean(cmd.enabled);
          break;
        case "set_ble_open_lid_popup":
          next.config.ble_open_lid_popup = Boolean(cmd.enabled);
          break;
        case "set_connect_on_wear":
          next.config.connect_on_wear = Boolean(cmd.enabled);
          break;
        case "enable_low_energy":
          next.features = { ...next.features, nearby: true, can_enable_nearby: false };
          break;
        case "set_notifications":
          next.config.notifications = Boolean(cmd.enabled);
          break;
        case "set_check_updates":
          next.config.check_updates = Boolean(cmd.enabled);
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
        case "set_mic_mode":
          next.aap.mic_mode = Number(cmd.mode);
          break;
        case "set_chime_volume":
          next.aap.chime_volume = Number(cmd.value);
          break;
        case "set_press_modes":
          next.config.press_modes = { ...next.config.press_modes, [next.active_mac]: Number(cmd.mask) };
          break;
        case "set_crown_direction":
          next.aap.crown_direction = cmd.direction as any;
          break;
        case "rename_device":
          if (next.device) next.device.name = String(cmd.name);
          next.aap.device_name = String(cmd.name);
          break;
        case "set_head_tracking":
          next.aap.imu.enabled = Boolean(cmd.enabled);
          break;
        case "set_sharing":
          next.features = { ...next.features, sharing: Boolean(cmd.enabled) };
          next.aap.sharing = { ...next.aap.sharing, others: 0 };
          break;
        case "pair_again":
          next.aap.sharing = { ...next.aap.sharing, others: 1 };
          break;
        case "set_heart_rate":
          next.aap.heart = cmd.enabled ? { ...HEART_OFF, status: "measuring" } : HEART_OFF;
          break;
        case "set_open_track":
          next.aap.imu.opentrack_enabled = Boolean(cmd.enabled);
          if (cmd.target) next.aap.imu.opentrack_target = String(cmd.target);
          break;
        case "set_spatial":
          next.config.spatial = {
            enabled: Boolean(cmd.enabled ?? next.config.spatial.enabled),
            follow: Boolean(cmd.follow ?? next.config.spatial.follow),
          };
          break;
        case "set_eq":
          next.config.eq = cmd.config as any;
          break;
      }
      return next;
    });
    return { ok: true };
  }, []);

  const runMicTest = useCallback(async () => {
    if (IS_TAURI) {
      const { invoke } = await import("@tauri-apps/api/core");
      try {
        await invoke("run_mic_test");
      } catch {
        // The backend reports failures as a mic-test event.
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
        });
      } else if (step <= totalSteps + 18) {
        setMicTest({
          phase: "playing",
          level: 0.12 + Math.abs(Math.cos(step * 0.8)) * 0.35,
          progress: 1,
        });
      } else {
        window.clearInterval(iv);
        setMicTest({ phase: "idle", level: 0, progress: 0 });
      }
    }, 85);
  }, []);

  // Auto-clear transient notices
  useEffect(() => {
    if (!notice) return;
    const t = window.setTimeout(() => setNotice(""), 5000);
    return () => window.clearTimeout(t);
  }, [notice]);

  return {
    snapshot,
    micTest,
    notice,
    dispatch,
    runMicTest,
  };
}
