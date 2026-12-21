import { Check, ChevronLeft } from "lucide-react";
import { ReactNode, useEffect, useState } from "react";
import pkg from "../../package.json";
import {
  Button,
  Group,
  IconButton,
  ProTag,
  Row,
  Segmented,
  Slider,
  Switch,
  Value,
} from "../components/ui";
import { openStorePage } from "../lib/store";
import { CommandResult, Entitlements, EqPreset, StateSnapshot, StemAction } from "../types/podstudio";
import { shortName } from "./Main";

export type SettingsPage = "settings" | "press" | "eq" | "license" | "diagnostics";

type Dispatch = (cmd: Record<string, unknown>, opts?: { quiet?: boolean }) => Promise<CommandResult>;

interface PageProps {
  snapshot: StateSnapshot;
  dispatch: Dispatch;
  go: (page: SettingsPage) => void;
  back: () => void;
  onPreviewPopup: () => void;
  /** Result of activating from a podstudio:// link, shown on the Pro page. */
  activation?: CommandResult | null;
}

function trialLabel(days: number | null) {
  return days === 1 ? "1 day left" : `${days ?? 0} days left`;
}

function proStatus(e: Entitlements) {
  if (e.tier === "pro") return "Active";
  if (e.tier === "trial") return `Trial · ${trialLabel(e.trial_days_left)}`;
  return null;
}

/* ── Shared page chrome ──────────────────────────────── */

function Page({ title, back, children }: { title: string; back: () => void; children: ReactNode }) {
  return (
    <div className="flex flex-col">
      <header className="flex items-center gap-1 px-2.5 pb-2 pt-3">
        <IconButton label="Back" onClick={back}>
          <ChevronLeft size={18} />
        </IconButton>
        <h2 className="m-0 text-title font-semibold text-fg">{title}</h2>
      </header>
      <div className="scroll flex max-h-[500px] flex-col gap-5 overflow-y-auto px-4 pb-4 pt-1">
        {children}
      </div>
    </div>
  );
}

const STEM_OPTIONS: { id: StemAction; label: string }[] = [
  { id: "noise_control", label: "Noise control" },
  { id: "siri", label: "Voice assistant" },
  { id: "play_pause", label: "Play / Pause" },
  { id: "next_track", label: "Next track" },
  { id: "prev_track", label: "Previous track" },
  { id: "off", label: "Off" },
];

const EQ_FREQS = ["60 Hz", "230 Hz", "910 Hz", "3.6 kHz", "14 kHz"];
const EQ_PRESETS: { id: EqPreset; label: string; bands: [number, number, number, number, number] }[] = [
  { id: "flat", label: "Flat", bands: [0, 0, 0, 0, 0] },
  { id: "studio_reference", label: "Studio", bands: [0.5, -0.5, 0.5, 1.0, 0.5] },
  { id: "bass_boost", label: "Bass", bands: [5.0, 3.0, 0.0, 0.5, 1.0] },
  { id: "vocal_boost", label: "Vocal", bands: [-1.5, 0.5, 3.5, 2.5, 0.5] },
  { id: "late_night", label: "Night", bands: [3.0, 1.5, 0.0, -1.5, -2.5] },
];

function presetLabel(id: EqPreset) {
  return EQ_PRESETS.find((p) => p.id === id)?.label ?? "Custom";
}

function connectionLabel(status: StateSnapshot["driver_status"]) {
  switch (status) {
    case "native_linux_l2cap":
    case "windows_kmdf_active":
      return "Full control";
    case "windows_ble_only":
      return "Battery only";
    default:
      return "Unavailable";
  }
}

/* ── Name row ────────────────────────────────────────── */

function NameRow({ name, enabled, onRename }: { name: string; enabled: boolean; onRename: (n: string) => void }) {
  const [editing, setEditing] = useState(false);
  const [text, setText] = useState(name);
  useEffect(() => {
    if (!editing) setText(name);
  }, [name, editing]);

  const commit = () => {
    const next = text.trim();
    setEditing(false);
    if (next && next !== name) onRename(next);
  };

  if (editing) {
    return (
      <Row label="Name">
        <input
          autoFocus
          spellCheck={false}
          value={text}
          maxLength={32}
          onChange={(e) => setText(e.target.value)}
          onBlur={commit}
          onKeyDown={(e) => {
            if (e.key === "Enter") commit();
            if (e.key === "Escape") {
              e.stopPropagation();
              setEditing(false);
            }
          }}
          className="h-7 w-44 rounded-control border-0 bg-fill px-2 text-right text-body text-fg outline-none focus:ring-2 focus:ring-accent"
        />
      </Row>
    );
  }
  return (
    <Row label="Name" onClick={enabled ? () => setEditing(true) : undefined}>
      <Value>{name}</Value>
    </Row>
  );
}

/* ── Settings root ───────────────────────────────────── */

export function SettingsRoot({ snapshot, dispatch, go, back, onPreviewPopup }: PageProps) {
  const { device, aap, audio, config, entitlements, driver_status, platform } = snapshot;
  const caps = device?.capabilities;
  const isPro = entitlements.tier !== "free";
  const ready = Boolean(device?.connected && aap.aap_connected && driver_status !== "windows_ble_only");
  const short = shortName(device?.model_name);
  const linux = platform !== "windows";

  const toggle = (action: string, value: boolean | null | undefined, label: string, detail?: string) => (
    <Row label={label} detail={detail} disabled={!ready}>
      <Switch
        label={label}
        checked={Boolean(value)}
        disabled={!ready}
        onChange={(enabled) => dispatch({ action, enabled })}
      />
    </Row>
  );

  const proRow = (label: string, detail: string | undefined, control: ReactNode) =>
    isPro ? (
      <Row label={label} detail={detail} disabled={!ready}>
        {control}
      </Row>
    ) : (
      <Row label={label} detail={detail} badge={<ProTag />} onClick={() => go("license")} chevron />
    );

  return (
    <Page title="Settings" back={back}>
      {device && (
        <Group title={device.model_name}>
          <NameRow
            name={device.name}
            enabled={ready}
            onRename={(name) => dispatch({ action: "rename_device", name })}
          />
          <Row label="Play sound" disabled={!ready}>
            {(caps?.single_battery ? ["both"] : ["left", "right", "both"]).map((side) => (
              <Button
                key={side}
                className="h-7 px-2.5 text-small capitalize"
                disabled={!ready}
                onClick={() => dispatch({ action: "play_find_my_chime", side })}
              >
                {caps?.single_battery ? "Play" : side}
              </Button>
            ))}
          </Row>
          {caps?.has_conversation_awareness &&
            toggle("set_conversation", aap.conversation_detect, "Conversation awareness", "Lowers media when you speak")}
          {caps?.has_adaptive_volume &&
            toggle("set_adaptive_volume", aap.adaptive_volume, "Personalized volume")}
          {caps?.has_loud_sound_reduction &&
            toggle("set_loud_sound_reduction", aap.loud_sound_reduction, "Loud sound reduction")}
          {caps?.has_one_bud_anc &&
            toggle("set_one_bud_anc", aap.one_bud_anc, `Noise control with one ${short === "AirPods" ? "AirPod" : "earbud"}`)}
          {caps?.has_head_gestures &&
            toggle("set_head_gestures", aap.head_gestures, "Head gestures", "Nod or shake to answer calls")}
          {caps?.has_ear_detection && (
            <Row label="Pause when removed">
              <Switch
                label="Pause when removed"
                checked={config.auto_pause}
                onChange={(enabled) => dispatch({ action: "set_auto_pause", enabled })}
              />
            </Row>
          )}
          {caps?.has_stem_controls && (
            <Row label="Press and hold" onClick={() => go("press")} disabled={!ready} chevron>
              <Value>
                {aap.stem_left === aap.stem_right
                  ? STEM_OPTIONS.find((o) => o.id === aap.stem_left)?.label
                  : "Custom"}
              </Value>
            </Row>
          )}
          {caps?.has_digital_crown && (
            <Row label="Reverse Digital Crown" disabled={!ready}>
              <Switch
                label="Reverse Digital Crown"
                checked={aap.crown_direction === "back_to_front"}
                disabled={!ready}
                onChange={(v) =>
                  dispatch({ action: "set_crown_direction", direction: v ? "back_to_front" : "front_to_back" })
                }
              />
            </Row>
          )}
        </Group>
      )}

      <Group title="Sound">
        {linux && (
          <Row label="Codec">
            <Segmented
              label="Codec"
              className="w-[132px]"
              options={[
                { value: "a2dp-sink", label: "AAC" },
                { value: "a2dp-sink-sbc_xq", label: "SBC-XQ" },
              ]}
              value={audio.active_profile}
              onChange={(profile) => dispatch({ action: "set_codec", profile })}
            />
          </Row>
        )}
        {linux && (
          <Row label="Keep stereo during calls" detail="Stops apps switching to low-quality headset mode">
            <Switch
              label="Keep stereo during calls"
              checked={!audio.autoswitch_headset}
              onChange={(enabled) => dispatch({ action: "set_anti_hfp", enabled })}
            />
          </Row>
        )}
        <Row
          label="Equalizer"
          badge={isPro ? undefined : <ProTag />}
          onClick={() => go(isPro ? "eq" : "license")}
          chevron
        >
          {isPro && <Value>{config.eq.enabled ? presetLabel(config.eq.preset) : "Off"}</Value>}
        </Row>
        {caps?.has_custom_transparency &&
          proRow(
            "Conversation boost",
            "Focuses transparency on voices in front of you",
            <Switch
              label="Conversation boost"
              checked={aap.custom_transparency.conversation_boost}
              disabled={!ready}
              onChange={(v) =>
                dispatch({
                  action: "set_custom_transparency",
                  config: { ...aap.custom_transparency, enabled: true, conversation_boost: v },
                })
              }
            />
          )}
      </Group>

      {caps?.has_head_tracking && (
        <Group>
          {proRow(
            "Head tracking",
            isPro && aap.imu.enabled
              ? `Yaw ${aap.imu.yaw_deg.toFixed(0)}°  ·  Pitch ${aap.imu.pitch_deg.toFixed(0)}°  ·  Roll ${aap.imu.roll_deg.toFixed(0)}°`
              : "Use your head as a camera control in games",
            <Switch
              label="Head tracking"
              checked={aap.imu.enabled}
              disabled={!ready}
              onChange={(enabled) => dispatch({ action: "set_head_tracking", enabled })}
            />
          )}
          {isPro && aap.imu.enabled && (
            <Row label="Send to OpenTrack" detail={config.opentrack_target}>
              <Switch
                label="Send to OpenTrack"
                checked={aap.imu.opentrack_enabled}
                onChange={(enabled) =>
                  dispatch({ action: "set_open_track", enabled, target: config.opentrack_target })
                }
              />
            </Row>
          )}
        </Group>
      )}

      <Group title="PodStudio">
        <Row label="Appearance">
          <Segmented
            label="Appearance"
            className="w-[168px]"
            options={[
              { value: "auto", label: "Auto" },
              { value: "light", label: "Light" },
              { value: "dark", label: "Dark" },
            ]}
            value={config.theme}
            onChange={(theme) => dispatch({ action: "set_theme", theme })}
          />
        </Row>
        <Row label="Pop-up when case opens">
          <Button
            variant="plain"
            className="h-7 px-2 text-small"
            onClick={onPreviewPopup}
          >
            Preview
          </Button>
          <Switch
            label="Pop-up when case opens"
            checked={config.ble_open_lid_popup}
            onChange={(enabled) => dispatch({ action: "set_ble_open_lid_popup", enabled })}
          />
        </Row>
        <Row label="Low battery alerts">
          <Switch
            label="Low battery alerts"
            checked={config.notifications}
            onChange={(enabled) => dispatch({ action: "set_notifications", enabled })}
          />
        </Row>
        <Row
          label={isPro ? "PodStudio Pro" : "Get PodStudio Pro"}
          detail={entitlements.trial_expired ? "Your trial has ended" : undefined}
          onClick={() => go("license")}
          chevron
        >
          {isPro && <Value>{proStatus(entitlements)}</Value>}
        </Row>
      </Group>

      <Group title="About">
        <Row label="Connection">
          <Value>{connectionLabel(driver_status)}</Value>
        </Row>
        <Row label="Diagnostics" onClick={() => go("diagnostics")} chevron />
        <Row label="Version">
          <Value>{pkg.version}</Value>
        </Row>
      </Group>
    </Page>
  );
}

/* ── Press and hold ──────────────────────────────────── */

export function PressHoldPage({ snapshot, dispatch, back }: PageProps) {
  const { aap } = snapshot;
  return (
    <Page title="Press and hold" back={back}>
      {(["left", "right"] as const).map((side) => {
        const current = side === "left" ? aap.stem_left : aap.stem_right;
        return (
          <Group key={side} title={side === "left" ? "Left" : "Right"}>
            {STEM_OPTIONS.map((o) => (
              <Row
                key={o.id}
                label={o.label}
                onClick={() => dispatch({ action: "set_stem_action", side, stem_action: o.id })}
              >
                {current === o.id && <Check size={15} className="text-accent" aria-label="Selected" />}
              </Row>
            ))}
          </Group>
        );
      })}
    </Page>
  );
}

/* ── Equalizer ───────────────────────────────────────── */

export function EqPage({ snapshot, dispatch, back }: PageProps) {
  const eq = snapshot.config.eq;
  const set = (next: Partial<typeof eq>) => dispatch({ action: "set_eq", config: { ...eq, ...next } });
  return (
    <Page title="Equalizer" back={back}>
      <Group>
        <Row label="Equalizer">
          <Switch label="Equalizer" checked={eq.enabled} onChange={(enabled) => set({ enabled })} />
        </Row>
      </Group>
      <Segmented
        label="Preset"
        disabled={!eq.enabled}
        options={EQ_PRESETS.map((p) => ({ value: p.id, label: p.label }))}
        value={eq.preset}
        onChange={(id) => {
          const p = EQ_PRESETS.find((x) => x.id === id)!;
          set({ preset: p.id, bands_db: p.bands });
        }}
      />
      <Group>
        {EQ_FREQS.map((freq, idx) => {
          const db = eq.bands_db[idx];
          return (
            <div key={freq} className="flex h-10 items-center gap-3 px-3">
              <span className="w-14 shrink-0 text-small text-fg-2">{freq}</span>
              <Slider
                label={`${freq} gain`}
                bipolar
                min={-8}
                max={8}
                step={0.5}
                value={db}
                disabled={!eq.enabled}
                onChange={(v) => {
                  const bands = [...eq.bands_db] as typeof eq.bands_db;
                  bands[idx] = v;
                  set({ preset: "custom", bands_db: bands });
                }}
              />
              <span className="w-12 shrink-0 text-right text-small text-fg-2 tabular-nums">
                {db > 0 ? "+" : ""}
                {db.toFixed(1)} dB
              </span>
            </div>
          );
        })}
      </Group>
    </Page>
  );
}

/* ── License ─────────────────────────────────────────── */

const PRO_FEATURES = [
  ["Full control on Windows", "Noise control and every setting, through the PodStudio driver"],
  ["Equalizer", "Five bands with presets"],
  ["Head tracking", "Live orientation, with OpenTrack output for games"],
  ["Conversation boost", "Clearer voices in Transparency"],
];

function maskKey(k: string) {
  return k.length <= 16 ? k : `${k.slice(0, 10)}…${k.slice(-6)}`;
}

function licenseHeadline(e: Entitlements) {
  if (e.tier === "trial") return `${trialLabel(e.trial_days_left)} in your Pro trial`;
  if (e.trial_expired) return "Your Pro trial has ended";
  return "Get more from your AirPods";
}

export function LicensePage({ snapshot, dispatch, back, activation }: PageProps) {
  const { entitlements: e, config } = snapshot;
  const licensed = e.tier === "pro";
  const [key, setKey] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (activation && !activation.ok) setError(activation.error ?? null);
  }, [activation]);

  const activate = async (value: string) => {
    setBusy(true);
    const res = await dispatch({ action: "set_license_key", key: value }, { quiet: true });
    setBusy(false);
    setError(res.ok ? null : (res.error ?? "That license key isn't valid."));
    if (res.ok) setKey("");
  };

  const features = (
    <Group>
      {PRO_FEATURES.map(([title, detail]) => (
        <Row key={title} label={title} detail={detail}>
          {e.tier !== "free" && <Check size={15} className="text-accent" aria-label="Included" />}
        </Row>
      ))}
    </Group>
  );

  if (licensed) {
    return (
      <Page title="PodStudio Pro" back={back}>
        {activation?.ok && (
          <p className="m-0 px-1 text-body text-fg">{activation.message ?? "PodStudio Pro is now active."}</p>
        )}
        {features}
        <Group title="License">
          {e.licensed_to && (
            <Row label="Licensed to">
              <Value>{e.licensed_to}</Value>
            </Row>
          )}
          <Row label="Covers">
            <Value>PodStudio 2</Value>
          </Row>
          {config.license_key && (
            <Row label="Key">
              <span className="font-mono text-small text-fg-2">{maskKey(config.license_key)}</span>
            </Row>
          )}
        </Group>
        <div className="flex justify-center">
          <Button variant="plain" className="text-fg-2" onClick={() => activate("")}>
            Remove license from this computer
          </Button>
        </div>
      </Page>
    );
  }

  return (
    <Page title="PodStudio Pro" back={back}>
      <div className="flex flex-col gap-1 px-1">
        <p className="m-0 text-body font-semibold text-fg">{licenseHeadline(e)}</p>
        <p className="m-0 text-small text-fg-2">
          {e.tier === "trial"
            ? "Everything below is unlocked. Afterwards, the free features keep working."
            : "One purchase. Every PodStudio 2 update included."}
        </p>
      </div>

      {features}

      <Button variant="primary" onClick={() => openStorePage("buy")}>
        Buy PodStudio Pro
      </Button>

      <form
        className="flex flex-col gap-2"
        onSubmit={(ev) => {
          ev.preventDefault();
          activate(key);
        }}
      >
        <label htmlFor="license" className="px-1 text-small font-medium text-fg-2">
          Already bought it? Enter your license key.
        </label>
        <div className="flex gap-2">
          <input
            id="license"
            value={key}
            spellCheck={false}
            autoComplete="off"
            onChange={(ev) => {
              setKey(ev.target.value);
              setError(null);
            }}
            placeholder="PS2-…"
            aria-invalid={Boolean(error)}
            aria-describedby={error ? "license-error" : undefined}
            className="h-8 min-w-0 flex-1 rounded-control border-0 bg-fill px-2.5 font-mono text-small text-fg outline-none placeholder:text-fg-3 focus:ring-2 focus:ring-accent"
          />
          <Button variant="secondary" type="submit" disabled={!key.trim() || busy}>
            Activate
          </Button>
        </div>
        {(error || e.license_error) && (
          <p id="license-error" role="alert" className="m-0 px-1 text-small text-bad">
            {error ?? e.license_error}
          </p>
        )}
        <button
          type="button"
          onClick={() => openStorePage("recover")}
          className="self-start border-0 bg-transparent px-1 text-small text-accent hover:underline"
        >
          Lost your key?
        </button>
      </form>
    </Page>
  );
}

/* ── Diagnostics ─────────────────────────────────────── */

const TRANSPORT: Record<StateSnapshot["driver_status"], string> = {
  native_linux_l2cap: "AAP over L2CAP (PSM 0x1001)",
  windows_kmdf_active: "AAP via KMDF driver",
  windows_ble_only: "BLE advertisements only",
  unavailable: "Not available",
};

export function DiagnosticsPage({ snapshot, back }: PageProps) {
  const { aap, device, packet_log } = snapshot;
  const [copied, setCopied] = useState(false);
  const mono = (v: string | undefined | null) => (
    <span className="max-w-[180px] truncate font-mono text-small text-fg-2">{v || "—"}</span>
  );
  return (
    <Page title="Diagnostics" back={back}>
      <Group title="Connection">
        <Row label="Transport">{mono(TRANSPORT[snapshot.driver_status])}</Row>
        <Row label="Platform">{mono(snapshot.platform)}</Row>
        <Row label="Address">{mono(device?.mac)}</Row>
      </Group>
      <Group title="Device">
        <Row label="Product ID">{mono(device?.product_id)}</Row>
        <Row label="Model">{mono(aap.model_number)}</Row>
        <Row label="Firmware">{mono(aap.firmware)}</Row>
        <Row label="Serial">{mono(aap.serial)}</Row>
      </Group>
      <section className="flex flex-col gap-1.5">
        <div className="flex items-center justify-between px-1">
          <h3 className="m-0 text-small font-medium text-fg-2">AAP packets · {packet_log.length}</h3>
          <Button
            variant="plain"
            className="h-6 px-1.5 text-small"
            disabled={packet_log.length === 0}
            onClick={async () => {
              await navigator.clipboard?.writeText(packet_log.join("\n"));
              setCopied(true);
              window.setTimeout(() => setCopied(false), 1500);
            }}
          >
            {copied ? "Copied" : "Copy"}
          </Button>
        </div>
        <pre className="scroll m-0 max-h-48 select-text overflow-auto rounded-group bg-raised p-3 font-mono text-small leading-5 text-fg-2">
          {packet_log.length ? packet_log.slice(-40).join("\n") : "Waiting for packets…"}
        </pre>
      </section>
    </Page>
  );
}
