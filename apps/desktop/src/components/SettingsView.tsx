import { motion } from "framer-motion";
import { useState } from "react";
import {
  ChevronLeft,
  Compass,
  Crown,
  KeyRound,
  Radio,
  Sliders,
  Sparkles,
  Terminal,
  Volume2,
} from "lucide-react";
import {
  EqPreset,
  StateSnapshot,
  StemAction,
} from "../types/podstudio";

interface SettingsViewProps {
  snapshot: StateSnapshot;
  onBack: () => void;
  onDispatch: (cmd: Record<string, unknown>) => void;
  onPreviewPopup: () => void;
}

function AppleSwitch({
  checked,
  disabled,
  onChange,
}: {
  checked: boolean;
  disabled?: boolean;
  onChange: (val: boolean) => void;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className="relative h-[20px] w-[36px] shrink-0 cursor-pointer rounded-full border-0 p-[2px] transition-colors disabled:cursor-not-allowed disabled:opacity-40"
      style={{ background: checked ? "var(--accent)" : "var(--pill-hover)" }}
    >
      <motion.span
        layout
        transition={{ type: "spring", stiffness: 520, damping: 32 }}
        className="block h-[16px] w-[16px] rounded-full bg-white shadow"
        style={{ marginLeft: checked ? "16px" : "0px" }}
      />
    </button>
  );
}

const EQ_FREQS = ["60Hz", "230Hz", "910Hz", "3.6k", "14k"];
const EQ_PRESETS: { id: EqPreset; label: string; bands: [number, number, number, number, number] }[] = [
  { id: "flat", label: "Flat", bands: [0, 0, 0, 0, 0] },
  { id: "studio_reference", label: "Studio", bands: [0.5, -0.5, 0.5, 1.0, 0.5] },
  { id: "bass_boost", label: "Bass", bands: [5.0, 3.0, 0.0, 0.5, 1.0] },
  { id: "vocal_boost", label: "Vocal", bands: [-1.5, 0.5, 3.5, 2.5, 0.5] },
  { id: "late_night", label: "Night", bands: [3.0, 1.5, 0.0, -1.5, -2.5] },
];

const STEM_OPTIONS: { id: StemAction; label: string }[] = [
  { id: "noise_control", label: "Noise Control" },
  { id: "siri", label: "Voice Assistant" },
  { id: "play_pause", label: "Play / Pause" },
  { id: "next_track", label: "Next Track" },
  { id: "off", label: "Off" },
];

export function SettingsView({
  snapshot,
  onBack,
  onDispatch,
  onPreviewPopup,
}: SettingsViewProps) {
  const { device, aap, audio, config, entitlements, driver_status } = snapshot;
  const caps = device?.capabilities;
  const isPro = entitlements.tier === "pro";
  const aapReady = Boolean(device?.connected && aap.aap_connected);

  const [renameText, setRenameText] = useState(device?.name || "AirPods Pro");
  const [licenseInput, setLicenseInput] = useState(config.license_key || "");
  const [showHex, setShowHex] = useState(false);

  const driverBadge =
    driver_status === "native_linux_l2cap"
      ? "Linux L2CAP 0x1001"
      : driver_status === "windows_kmdf_active"
        ? "Windows KMDF Active"
        : driver_status === "windows_ble_only"
          ? "Windows BLE Mode"
          : "Offline";

  return (
    <div className="flex h-full flex-col gap-2">
      {/* Header */}
      <div className="flex items-center justify-between">
        <button
          type="button"
          onClick={onBack}
          className="flex cursor-pointer items-center gap-0.5 rounded-lg border-0 bg-transparent px-1.5 py-1 text-[11.5px] font-medium transition-colors"
          style={{ color: "var(--accent)" }}
        >
          <ChevronLeft size={14} />
          Back
        </button>
        <span className="text-[12.5px] font-semibold">Settings</span>
        <span
          className="rounded-full px-2 py-[2px] text-[9.5px] font-semibold uppercase tracking-wide"
          style={{
            background: isPro ? "rgba(10, 132, 255, 0.18)" : "var(--pill-bg)",
            color: isPro ? "var(--accent)" : "var(--text-secondary)",
          }}
        >
          {isPro ? "Pro" : "Free"}
        </span>
      </div>

      {/* Scrollable Control Center groups */}
      <div className="cc-scroll flex max-h-[455px] flex-col gap-2 overflow-y-auto overflow-x-hidden pr-0.5">
        {/* 1. Appearance & Audio */}
        <div className="cc-module flex flex-col gap-2.5 px-3 py-2.5">
          <div className="flex items-center justify-between">
            <span className="text-[11.5px]">Appearance</span>
            <div
              className="relative flex rounded-[8px] p-[2px]"
              style={{ background: "var(--seg-track)" }}
            >
              {(["dark", "light", "auto"] as const).map((t) => {
                const active = config.theme === t;
                return (
                  <button
                    key={t}
                    type="button"
                    onClick={() => onDispatch({ action: "set_theme", theme: t })}
                    className="relative z-10 cursor-pointer rounded-[6px] border-0 bg-transparent px-2 py-[2px] text-[10.5px] capitalize"
                    style={{
                      color: active ? "var(--text-primary)" : "var(--text-secondary)",
                      fontWeight: active ? 600 : 500,
                    }}
                  >
                    {active && (
                      <motion.span
                        layoutId="theme-seg-pill"
                        transition={{ type: "spring", stiffness: 520, damping: 36 }}
                        className="absolute inset-0 -z-10 rounded-[6px]"
                        style={{
                          background: "var(--seg-thumb)",
                          boxShadow: "var(--seg-thumb-shadow)",
                        }}
                      />
                    )}
                    {t}
                  </button>
                );
              })}
            </div>
          </div>

          <div className="flex items-center justify-between">
            <span className="text-[11.5px]">Audio Codec</span>
            <div className="flex rounded-[8px] p-[2px]" style={{ background: "var(--seg-track)" }}>
              {[
                { id: "a2dp-sink", label: "AAC" },
                { id: "a2dp-sink-sbc_xq", label: "SBC-XQ" },
              ].map((c) => {
                const active = audio.active_profile === c.id;
                return (
                  <button
                    key={c.id}
                    type="button"
                    onClick={() => onDispatch({ action: "set_codec", profile: c.id })}
                    className="cursor-pointer rounded-[6px] border-0 px-2 py-[2px] text-[10.5px]"
                    style={{
                      background: active ? "var(--seg-thumb)" : "transparent",
                      color: active ? "var(--text-primary)" : "var(--text-secondary)",
                      fontWeight: active ? 600 : 500,
                    }}
                  >
                    {c.label}
                  </button>
                );
              })}
            </div>
          </div>

          <div className="flex items-center justify-between">
            <span className="text-[11.5px]">Keep Stereo (Anti-HFP)</span>
            <AppleSwitch
              checked={!audio.autoswitch_headset}
              onChange={(v) => onDispatch({ action: "set_anti_hfp", enabled: v })}
            />
          </div>

          <div className="flex items-center justify-between">
            <span className="text-[11.5px]">Auto-Pause on Ear Removal</span>
            <AppleSwitch
              checked={config.auto_pause}
              onChange={(v) => onDispatch({ action: "set_auto_pause", enabled: v })}
            />
          </div>

          <div className="flex items-center justify-between">
            <div className="flex items-center gap-1.5">
              <span className="text-[11.5px]">Open-Lid BLE Pop-up</span>
              <button
                type="button"
                onClick={onPreviewPopup}
                className="cursor-pointer rounded-full border-0 px-1.5 py-[1px] text-[9.5px] font-medium"
                style={{ background: "var(--pill-bg)", color: "var(--accent)" }}
              >
                Preview
              </button>
            </div>
            <AppleSwitch
              checked={config.ble_open_lid_popup}
              onChange={(v) => onDispatch({ action: "set_ble_open_lid_popup", enabled: v })}
            />
          </div>
        </div>

        {/* 2. On-Chip Hardware Controls (Capability-Aware) */}
        <div className="cc-module flex flex-col gap-2.5 px-3 py-2.5">
          <span
            className="text-[10.5px] font-semibold uppercase tracking-wider"
            style={{ color: "var(--text-secondary)" }}
          >
            Hardware &amp; AAP Controls
          </span>

          {/* On-chip Rename (AAP 0x1A) */}
          <div className="flex items-center gap-1.5">
            <input
              type="text"
              value={renameText}
              onChange={(e) => setRenameText(e.target.value)}
              placeholder="AirPods name…"
              className="h-[26px] min-w-0 flex-1 rounded-lg border-0 px-2 text-[11px] outline-none"
              style={{ background: "var(--input-bg)", color: "var(--text-primary)" }}
            />
            <button
              type="button"
              disabled={!aapReady}
              onClick={() => onDispatch({ action: "rename_device", name: renameText })}
              className="h-[26px] shrink-0 cursor-pointer rounded-lg border-0 px-2.5 text-[10.5px] font-medium disabled:opacity-40"
              style={{ background: "var(--pill-bg)", color: "var(--text-primary)" }}
            >
              Rename
            </button>
          </div>

          {/* Find My Chime (L / R / Both) */}
          <div className="flex items-center justify-between">
            <span className="flex items-center gap-1.5 text-[11.5px]">
              <Volume2 size={12} style={{ color: "var(--text-secondary)" }} />
              Play Locate Chime
            </span>
            <div className="flex gap-1">
              {(["left", "right", "both"] as const).map((side) => (
                <button
                  key={side}
                  type="button"
                  disabled={!aapReady}
                  onClick={() => onDispatch({ action: "play_find_my_chime", side })}
                  className="cursor-pointer rounded-md border-0 px-2 py-[2px] text-[10px] font-medium uppercase disabled:opacity-40"
                  style={{ background: "var(--pill-bg)", color: "var(--text-primary)" }}
                >
                  {side === "left" ? "L" : side === "right" ? "R" : "Both"}
                </button>
              ))}
            </div>
          </div>

          {caps?.has_conversation_awareness && (
            <div className="flex items-center justify-between">
              <span className="text-[11.5px]">Conversation Awareness</span>
              <AppleSwitch
                checked={Boolean(aap.conversation_detect)}
                disabled={!aapReady}
                onChange={(v) => onDispatch({ action: "set_conversation", enabled: v })}
              />
            </div>
          )}

          {caps?.has_adaptive_volume && (
            <div className="flex items-center justify-between">
              <span className="text-[11.5px]">Personalized Volume</span>
              <AppleSwitch
                checked={Boolean(aap.adaptive_volume)}
                disabled={!aapReady}
                onChange={(v) => onDispatch({ action: "set_adaptive_volume", enabled: v })}
              />
            </div>
          )}

          {caps?.has_head_gestures && (
            <div className="flex items-center justify-between">
              <span className="text-[11.5px]">Head Gestures (Nod / Shake)</span>
              <AppleSwitch
                checked={Boolean(aap.head_gestures)}
                disabled={!aapReady}
                onChange={(v) => onDispatch({ action: "set_head_gestures", enabled: v })}
              />
            </div>
          )}

          {caps?.has_one_bud_anc && (
            <div className="flex items-center justify-between">
              <span className="text-[11.5px]">Noise Control with One AirPod</span>
              <AppleSwitch
                checked={Boolean(aap.one_bud_anc)}
                disabled={!aapReady}
                onChange={(v) => onDispatch({ action: "set_one_bud_anc", enabled: v })}
              />
            </div>
          )}

          {caps?.has_loud_sound_reduction && (
            <div className="flex items-center justify-between">
              <span className="text-[11.5px]">Loud Sound Reduction</span>
              <AppleSwitch
                checked={Boolean(aap.loud_sound_reduction)}
                disabled={!aapReady}
                onChange={(v) => onDispatch({ action: "set_loud_sound_reduction", enabled: v })}
              />
            </div>
          )}

          {/* Stem Controls OR Digital Crown */}
          {caps?.has_stem_controls && (
            <div className="grid grid-cols-2 gap-1.5 pt-0.5">
              {(["left", "right"] as const).map((side) => (
                <label key={side} className="flex flex-col gap-1 text-[10px]">
                  <span style={{ color: "var(--text-secondary)" }}>
                    {side === "left" ? "Left Stem Hold" : "Right Stem Hold"}
                  </span>
                  <select
                    disabled={!aapReady}
                    value={side === "left" ? aap.stem_left : aap.stem_right}
                    onChange={(e) =>
                      onDispatch({
                        action: "set_stem_action",
                        side,
                        stem_action: e.target.value,
                      })
                    }
                    className="h-[24px] rounded-md border-0 px-1.5 text-[10.5px] outline-none"
                    style={{ background: "var(--input-bg)", color: "var(--text-primary)" }}
                  >
                    {STEM_OPTIONS.map((o) => (
                      <option key={o.id} value={o.id} className="text-black">
                        {o.label}
                      </option>
                    ))}
                  </select>
                </label>
              ))}
            </div>
          )}

          {caps?.has_digital_crown && (
            <div className="flex items-center justify-between">
              <span className="text-[11.5px]">Digital Crown Rotation</span>
              <div className="flex rounded-[8px] p-[2px]" style={{ background: "var(--seg-track)" }}>
                {[
                  { id: "front_to_back", label: "Front→Back" },
                  { id: "back_to_front", label: "Back→Front" },
                ].map((d) => {
                  const active = aap.crown_direction === d.id;
                  return (
                    <button
                      key={d.id}
                      type="button"
                      onClick={() => onDispatch({ action: "set_crown_direction", direction: d.id })}
                      className="cursor-pointer rounded-[6px] border-0 px-2 py-[2px] text-[10px]"
                      style={{
                        background: active ? "var(--seg-thumb)" : "transparent",
                        color: active ? "var(--text-primary)" : "var(--text-secondary)",
                      }}
                    >
                      {d.label}
                    </button>
                  );
                })}
              </div>
            </div>
          )}
        </div>

        {/* 3. Pro Studio Lab: Head Tracking IMU + 5-Band EQ + Custom Transparency */}
        <div className="cc-module flex flex-col gap-2.5 px-3 py-2.5">
          <div className="flex items-center justify-between">
            <span className="flex items-center gap-1.5 text-[10.5px] font-semibold uppercase tracking-wider" style={{ color: "var(--accent)" }}>
              <Sparkles size={11} />
              PodStudio Pro Lab
            </span>
            {!isPro && (
              <span className="text-[9.5px]" style={{ color: "var(--text-secondary)" }}>
                Pro Tier
              </span>
            )}
          </div>

          {/* Head Tracking IMU (AAP 0x17) + OpenTrack UDP */}
          {caps?.has_head_tracking && (
            <div className="flex flex-col gap-2">
              <div className="flex items-center justify-between">
                <span className="flex items-center gap-1.5 text-[11.5px]">
                  <Compass size={12} style={{ color: "var(--text-secondary)" }} />
                  Head Tracking IMU (0x17)
                </span>
                <AppleSwitch
                  checked={aap.imu.enabled}
                  disabled={!aapReady || !isPro}
                  onChange={(v) => onDispatch({ action: "set_head_tracking", enabled: v })}
                />
              </div>

              {aap.imu.enabled && (
                <div
                  className="flex items-center justify-between rounded-xl px-2.5 py-2"
                  style={{ background: "var(--input-bg)" }}
                >
                  {/* 3D CSS Perspective Spatial Orb */}
                  <div className="flex items-center gap-2.5">
                    <div
                      className="flex h-10 w-10 items-center justify-center rounded-full"
                      style={{
                        background: "radial-gradient(circle at 35% 30%, #0A84FF, #1D1D3B)",
                        transform: `perspective(120px) rotateY(${aap.imu.yaw_deg}deg) rotateX(${-aap.imu.pitch_deg}deg) rotateZ(${aap.imu.roll_deg}deg)`,
                        transition: "transform 45ms linear",
                        boxShadow: "0 4px 14px rgba(10,132,255,0.4)",
                      }}
                    >
                      <div className="h-2 w-2 rounded-full bg-white/90" />
                    </div>
                    <div className="flex flex-col text-[10px]" style={{ fontFamily: "var(--font-mono)" }}>
                      <span>YAW {aap.imu.yaw_deg.toFixed(1)}°</span>
                      <span style={{ color: "var(--text-secondary)" }}>
                        P {aap.imu.pitch_deg.toFixed(1)}° · R {aap.imu.roll_deg.toFixed(1)}°
                      </span>
                    </div>
                  </div>

                  <button
                    type="button"
                    onClick={() =>
                      onDispatch({
                        action: "set_open_track",
                        enabled: !aap.imu.opentrack_enabled,
                        target: config.opentrack_target,
                      })
                    }
                    className="flex cursor-pointer items-center gap-1 rounded-full border-0 px-2 py-1 text-[9.5px] font-semibold"
                    style={{
                      background: aap.imu.opentrack_enabled
                        ? "rgba(48, 209, 88, 0.22)"
                        : "var(--pill-bg)",
                      color: aap.imu.opentrack_enabled ? "#30D158" : "var(--text-secondary)",
                    }}
                  >
                    <Radio size={10} />
                    OpenTrack
                  </button>
                </div>
              )}
            </div>
          )}

          {/* 5-Band Studio EQ */}
          <div className="flex flex-col gap-1.5 pt-0.5">
            <div className="flex items-center justify-between">
              <span className="flex items-center gap-1.5 text-[11.5px]">
                <Sliders size={12} style={{ color: "var(--text-secondary)" }} />
                5-Band Studio EQ
              </span>
              <AppleSwitch
                checked={config.eq.enabled}
                disabled={!isPro}
                onChange={(v) =>
                  onDispatch({
                    action: "set_eq",
                    config: { ...config.eq, enabled: v },
                  })
                }
              />
            </div>

            {config.eq.enabled && (
              <>
                <div className="flex gap-1">
                  {EQ_PRESETS.map((p) => {
                    const active = config.eq.preset === p.id;
                    return (
                      <button
                        key={p.id}
                        type="button"
                        onClick={() =>
                          onDispatch({
                            action: "set_eq",
                            config: { enabled: true, preset: p.id, bands_db: p.bands },
                          })
                        }
                        className="flex-1 cursor-pointer rounded-md border-0 py-[3px] text-[9.5px] font-medium"
                        style={{
                          background: active ? "var(--accent)" : "var(--pill-bg)",
                          color: active ? "#FFFFFF" : "var(--text-secondary)",
                        }}
                      >
                        {p.label}
                      </button>
                    );
                  })}
                </div>
                <div className="grid grid-cols-5 gap-1.5 pt-1">
                  {EQ_FREQS.map((freq, idx) => {
                    const db = config.eq.bands_db[idx];
                    return (
                      <div key={freq} className="flex flex-col items-center gap-1">
                        <span className="text-[9px]" style={{ color: "var(--text-secondary)" }}>
                          {db > 0 ? `+${db.toFixed(0)}` : db.toFixed(0)}
                        </span>
                        <input
                          type="range"
                          min={-8}
                          max={8}
                          step={0.5}
                          value={db}
                          onChange={(e) => {
                            const nextBands = [...config.eq.bands_db] as [
                              number,
                              number,
                              number,
                              number,
                              number,
                            ];
                            nextBands[idx] = Number(e.target.value);
                            onDispatch({
                              action: "set_eq",
                              config: { enabled: true, preset: "custom", bands_db: nextBands },
                            });
                          }}
                          className="apple-thin"
                          style={{
                            writingMode: "vertical-lr",
                            direction: "rtl",
                            width: 5,
                            height: 44,
                            background: "var(--vol-track)",
                          }}
                        />
                        <span className="text-[8.5px]" style={{ color: "var(--text-tertiary)" }}>
                          {freq}
                        </span>
                      </div>
                    );
                  })}
                </div>
              </>
            )}
          </div>

          {/* Custom Transparency Boost (AAP 0x53) */}
          {caps?.has_custom_transparency && (
            <div className="flex items-center justify-between pt-0.5">
              <span className="text-[11.5px]">Conversation Boost (0x53)</span>
              <AppleSwitch
                checked={aap.custom_transparency.conversation_boost}
                disabled={!aapReady || !isPro}
                onChange={(v) =>
                  onDispatch({
                    action: "set_custom_transparency",
                    config: {
                      ...aap.custom_transparency,
                      enabled: true,
                      conversation_boost: v,
                    },
                  })
                }
              />
            </div>
          )}
        </div>

        {/* 4. Open-Core License & Diagnostics */}
        <div className="cc-module flex flex-col gap-2 px-3 py-2.5">
          <div className="flex items-center justify-between text-[10.5px]">
            <span style={{ color: "var(--text-secondary)" }}>Transport</span>
            <span style={{ fontFamily: "var(--font-mono)" }}>{driverBadge}</span>
          </div>
          <div className="flex items-center justify-between text-[10.5px]">
            <span style={{ color: "var(--text-secondary)" }}>Model / Firmware</span>
            <span style={{ fontFamily: "var(--font-mono)" }}>
              {aap.model_number || "—"} · {aap.firmware ? aap.firmware.slice(0, 12) : "—"}
            </span>
          </div>

          <div className="flex items-center gap-1.5 pt-0.5">
            <KeyRound size={12} style={{ color: "var(--text-secondary)" }} />
            <input
              type="text"
              value={licenseInput}
              onChange={(e) => setLicenseInput(e.target.value)}
              placeholder="PODS-PRO-XXXX-XXXX-XX"
              className="h-[24px] min-w-0 flex-1 rounded-md border-0 px-2 text-[10px] outline-none"
              style={{
                background: "var(--input-bg)",
                color: "var(--text-primary)",
                fontFamily: "var(--font-mono)",
              }}
            />
            <button
              type="button"
              onClick={() => onDispatch({ action: "set_license_key", key: licenseInput })}
              className="flex h-[24px] cursor-pointer items-center gap-1 rounded-md border-0 px-2 text-[10px] font-medium"
              style={{ background: "var(--pill-bg)", color: "var(--text-primary)" }}
            >
              <Crown size={10} />
              Apply
            </button>
          </div>

          <button
            type="button"
            onClick={() => setShowHex((v) => !v)}
            className="flex cursor-pointer items-center justify-between rounded-md border-0 bg-transparent px-0 py-0.5 text-[10.5px]"
            style={{ color: "var(--text-secondary)" }}
          >
            <span className="flex items-center gap-1.5">
              <Terminal size={11} />
              AAP Packet Inspector ({snapshot.packet_log.length})
            </span>
            <span>{showHex ? "Hide" : "Show"}</span>
          </button>

          {showHex && (
            <div
              className="cc-scroll max-h-[84px] overflow-y-auto rounded-lg p-2 text-[9px] leading-relaxed"
              style={{
                background: "var(--input-bg)",
                color: "var(--text-secondary)",
                fontFamily: "var(--font-mono)",
              }}
            >
              {snapshot.packet_log.length === 0
                ? "Waiting for AAP frames…"
                : snapshot.packet_log.slice(-10).map((line, i) => <div key={i}>{line}</div>)}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
