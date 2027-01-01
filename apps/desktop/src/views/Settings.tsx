import { Check, ChevronLeft, Pencil, X } from "lucide-react";
import { KeyboardEvent, ReactNode, useEffect, useRef, useState } from "react";
import pkg from "../../package.json";
import { Button, Group, IconButton, Row, Segmented, Slider, Switch, Tag, Value, cx } from "../components/ui";
import { t } from "../lib/i18n";
import { TRANSPORT, buildReport } from "../lib/report";
import { openDeviceForm, openProjectPage } from "../lib/system";
import {
  CommandResult,
  EqPreset,
  MODE_ADAPTIVE,
  MODE_ANC,
  MODE_OFF,
  MODE_TRANSPARENCY,
  StateSnapshot,
  Transparency,
  TransparencyEar,
} from "../types/podstudio";

export type SettingsPage =
  | "settings"
  | "press"
  | "eq"
  | "spatial"
  | "sharing"
  | "more"
  | "extras"
  | "transparency"
  | "advanced"
  | "diagnostics";

type Dispatch = (cmd: Record<string, unknown>, opts?: { quiet?: boolean }) => Promise<CommandResult>;

interface PageProps {
  snapshot: StateSnapshot;
  notice: string;
  dispatch: Dispatch;
  go: (page: SettingsPage) => void;
  back: () => void;
  onPreviewPopup: () => void;
}

/* ── Shared page chrome ──────────────────────────────── */

function Page({
  title,
  back,
  notice,
  action,
  children,
}: {
  title: string;
  back: () => void;
  notice: string;
  action?: ReactNode;
  children: ReactNode;
}) {
  return (
    <div className="flex flex-col">
      <header className="flex items-center gap-1 px-2.5 pb-2 pt-3">
        <IconButton label={t.back} onClick={back}>
          <ChevronLeft size={18} />
        </IconButton>
        <h2 className="m-0 flex-1 truncate text-title font-semibold text-fg">{title}</h2>
        {action}
      </header>
      <div className="scroll flex max-h-[600px] flex-col gap-5 overflow-y-auto px-4 pb-4 pt-1">
        {children}
      </div>
      {notice && (
        <p role="alert" className="m-0 border-t border-line px-4 py-2.5 text-small text-bad">
          {notice}
        </p>
      )}
    </div>
  );
}

const EQ_FREQS = ["60 Hz", "230 Hz", "910 Hz", "3.6 kHz", "14 kHz"];
type Bands = [number, number, number, number, number];
const EQ_PRESETS: Record<keyof typeof t.presets, Bands> = {
  flat: [0, 0, 0, 0, 0],
  studio_reference: [0.5, -0.5, 0.5, 1.0, 0.5],
  bass_boost: [5.0, 3.0, 0.0, 0.5, 1.0],
  vocal_boost: [-1.5, 0.5, 3.5, 2.5, 0.5],
  late_night: [3.0, 1.5, 0.0, -1.5, -2.5],
};

const presetLabel = (id: EqPreset) => (t.presets as Partial<Record<EqPreset, string>>)[id] ?? t.custom;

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
      <Row label={t.name}>
        <input
          autoFocus
          spellCheck={false}
          aria-label={t.name}
          value={text}
          maxLength={32}
          onChange={(e) => setText(e.target.value)}
          onFocus={(e) => e.target.select()}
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
    <Row label={t.name}>
      <span className="max-w-[190px] truncate text-body text-fg-2">{name}</span>
      {enabled && (
        <IconButton label={t.rename} className="-mr-2 h-7 w-7" onClick={() => setEditing(true)}>
          <Pencil size={13} />
        </IconButton>
      )}
    </Row>
  );
}

/* ── Settings ────────────────────────────────────────── */

/** A row with a switch. */
function Toggle({
  label,
  detail,
  checked,
  disabled = false,
  onChange,
  children,
}: {
  label: string;
  detail?: ReactNode;
  checked: boolean;
  disabled?: boolean;
  onChange: (on: boolean) => void;
  children?: ReactNode;
}) {
  return (
    <Row label={label} detail={detail} disabled={disabled}>
      {children}
      <Switch label={label} checked={checked} disabled={disabled} onChange={onChange} />
    </Row>
  );
}

const isReady = ({ device, aap, features }: StateSnapshot) =>
  Boolean(features.controls && device?.connected && aap.aap_connected);

/**
 * Whether to show something the headphones keep: once they're answering, only what they say
 * they have. Before that, what their model should have.
 */
const offers = (snapshot: StateSnapshot, expected: boolean | undefined, value: unknown) =>
  snapshot.features.controls && Boolean(expected) && (!isReady(snapshot) || value !== null);

/** Why some settings are dimmed. */
function ConnectHint({ snapshot }: { snapshot: StateSnapshot }) {
  const dimmed = snapshot.features.controls && snapshot.device && !snapshot.device.connected;
  return dimmed ? <p className="-mt-3 mb-0 px-1 text-small text-fg-2">{t.connectToChange}</p> : null;
}

/** What everybody uses. The rest is in `MorePage` and `AdvancedPage`. */
export function SettingsRoot({ snapshot, notice, dispatch, go, back }: PageProps) {
  const { device, aap, config, features } = snapshot;
  const caps = device?.capabilities;
  const ready = isReady(snapshot);

  return (
    <Page title={t.settings} back={back} notice={notice}>
      {device && caps && (
        <Group title={device.model_name}>
          <NameRow
            name={device.name}
            enabled={ready}
            onRename={(name) => dispatch({ action: "rename_device", name })}
          />
          {caps.has_ear_detection && (
            <Toggle
              label={t.autoPause}
              detail={t.autoPauseDetail}
              checked={config.auto_pause}
              onChange={(enabled) => dispatch({ action: "set_auto_pause", enabled })}
            />
          )}
          {/* On Windows, only the driver gets the keys that tell them from someone else's. */}
          {features.connect && features.nearby && snapshot.windows_components?.kmdf_installed !== false && (
            <Toggle
              label={t.connectOnWear}
              detail={t.connectOnWearDetail}
              checked={config.connect_on_wear}
              onChange={(enabled) => dispatch({ action: "set_connect_on_wear", enabled })}
            />
          )}
          {offers(snapshot, caps.has_conversation_awareness, aap.conversation_detect) && (
            <Toggle
              label={t.conversation}
              detail={t.conversationDetail}
              checked={Boolean(aap.conversation_detect)}
              disabled={!ready}
              onChange={(enabled) => dispatch({ action: "set_conversation", enabled })}
            />
          )}
          {features.controls && caps.has_stem_controls && caps.has_transparency && (
            <Row
              label={t.pressAndHold}
              detail={t.pressAndHoldDetail}
              onClick={() => go("press")}
              disabled={!ready}
              chevron
            />
          )}
          {features.equalizer && (
            <Row label={t.spatial} onClick={() => go("spatial")} chevron>
              <Value>{config.spatial.enabled ? t.on : t.off}</Value>
            </Row>
          )}
          {features.equalizer && (
            <Row label={t.equalizer} onClick={() => go("eq")} chevron>
              <Value>{config.eq.enabled ? presetLabel(config.eq.preset) : t.off}</Value>
            </Row>
          )}
        </Group>
      )}
      <ConnectHint snapshot={snapshot} />

      <Group title={t.app}>
        {features.sharing !== null && (
          <Row label={t.sharing} onClick={() => go("sharing")} chevron>
            <Value>{features.sharing ? t.on : t.off}</Value>
          </Row>
        )}
        {features.notifications && (
          <Toggle
            label={t.lowBattery}
            checked={config.notifications}
            onChange={(enabled) => dispatch({ action: "set_notifications", enabled })}
          />
        )}
        <Row label={t.appearance}>
          <Segmented
            label={t.appearance}
            className="w-[168px]"
            options={[
              { value: "auto", label: t.auto },
              { value: "light", label: t.light },
              { value: "dark", label: t.dark },
            ]}
            value={config.theme}
            onChange={(theme) => dispatch({ action: "set_theme", theme })}
          />
        </Row>
      </Group>
      <Group>
        <Row label={t.moreSettings} onClick={() => go("more")} chevron />
      </Group>
    </Page>
  );
}

/** Set once, or for some people only. */
export function MorePage({ snapshot, notice, dispatch, go, back, onPreviewPopup }: PageProps) {
  const { device, aap, audio, config, features } = snapshot;
  const caps = device?.capabilities;
  const ready = isReady(snapshot);

  // They keep this one apart, and only show it to who they take for an Apple device.
  const [loudSounds, setLoudSounds] = useState<boolean | null>(null);
  const asksLoudSounds = ready && Boolean(features.sharing && caps?.has_loud_sound_reduction);
  useEffect(() => {
    let here = true;
    setLoudSounds(null);
    if (asksLoudSounds) {
      dispatch({ action: "get_loud_sounds" }, { quiet: true }).then(
        ({ loud_sounds }) => here && setLoudSounds(loud_sounds ?? null)
      );
    }
    return () => {
      here = false;
    };
  }, [asksLoudSounds, device?.mac, dispatch]);

  const listening = [
    offers(snapshot, caps?.has_adaptive_volume, aap.adaptive_volume) && (
      <Toggle
        key="volume"
        label={t.personalizedVolume}
        detail={t.personalizedVolumeDetail}
        checked={Boolean(aap.adaptive_volume)}
        disabled={!ready}
        onChange={(enabled) => dispatch({ action: "set_adaptive_volume", enabled })}
      />
    ),
    offers(snapshot, caps?.has_one_bud_anc, aap.one_bud_anc) && (
      <Toggle
        key="one"
        label={t.oneBud}
        detail={t.oneBudDetail}
        checked={Boolean(aap.one_bud_anc)}
        disabled={!ready}
        onChange={(enabled) => dispatch({ action: "set_one_bud_anc", enabled })}
      />
    ),
    loudSounds !== null && (
      <Toggle
        key="loud"
        label={t.loudSounds}
        detail={t.loudSoundsDetail}
        checked={loudSounds}
        onChange={async (enabled) => {
          setLoudSounds(enabled);
          const { loud_sounds } = await dispatch({ action: "set_loud_sounds", enabled });
          setLoudSounds(loud_sounds ?? !enabled);
        }}
      />
    ),
    features.controls && caps?.has_custom_transparency && features.sharing !== null && (
      <Row
        key="transparency"
        label={t.customTransparency}
        detail={t.customTransparencyDetail}
        onClick={() => go("transparency")}
        disabled={!ready}
        chevron
      />
    ),
    offers(snapshot, caps?.has_digital_crown, aap.crown_direction) && (
      <Toggle
        key="crown"
        label={t.reverseCrown}
        detail={t.reverseCrownDetail}
        checked={aap.crown_direction === "back_to_front"}
        disabled={!ready}
        onChange={(on) =>
          dispatch({ action: "set_crown_direction", direction: on ? "back_to_front" : "front_to_back" })
        }
      />
    ),
  ].filter(Boolean);

  return (
    <Page title={t.moreSettings} back={back} notice={notice}>
      {listening.length > 0 && <Group title={device?.model_name}>{listening}</Group>}
      {listening.length > 0 && <ConnectHint snapshot={snapshot} />}
      <Group title={t.app}>
        {(audio.stereo_mic || snapshot.platform === "windows") && (
          <Toggle
            label={t.pauseOnMic}
            detail={t.pauseOnMicDetail}
            checked={config.pause_on_mic}
            onChange={(enabled) => dispatch({ action: "set_pause_on_mic", enabled })}
          />
        )}
        {snapshot.platform === "windows" && (
          <Toggle
            label={t.startWithSystem}
            detail={t.startWithSystemDetail}
            checked={Boolean(snapshot.windows_components?.autostart_enabled ?? config.autostart)}
            onChange={(enabled) => dispatch({ action: "set_autostart", enabled })}
          />
        )}
        <Toggle
          label={t.popup}
          detail={features.nearby ? t.popupDetail : t.popupNoLe}
          checked={config.ble_open_lid_popup}
          onChange={(enabled) => dispatch({ action: "set_ble_open_lid_popup", enabled })}
        >
          {device && (
            <Button variant="plain" size="sm" onClick={onPreviewPopup}>
              {t.preview}
            </Button>
          )}
        </Toggle>
        <Toggle
          label={t.checkUpdates}
          detail={t.checkUpdatesDetail}
          checked={config.check_updates}
          onChange={(enabled) => dispatch({ action: "set_check_updates", enabled })}
        />
      </Group>
      <Group>
        {snapshot.windows_components && (
          <Row label={t.extras} detail={t.extrasDetail} onClick={() => go("extras")} chevron />
        )}
        {device && (
          <Row
            label={t.tellUs}
            detail={t.tellUsDetail(device.model_name)}
            onClick={() => openDeviceForm(snapshot)}
            chevron
          />
        )}
        <Row label={t.advanced} detail={features.controls && t.advancedDetail} onClick={() => go("advanced")} chevron />
      </Group>
    </Page>
  );
}

/* ── Only on Windows ─────────────────────────────────── */

/** What was pressed, such as `Ctrl+Alt+P`. Null if it can't be a shortcut. */
function shortcutFrom(e: KeyboardEvent): string | null {
  // With Ctrl+Alt many keyboards write other symbols, so then it's the key that counts.
  const key = /^[a-z0-9]$/i.test(e.key)
    ? e.key.toUpperCase()
    : /^F([1-9]|1[0-2])$/.test(e.key)
      ? e.key
      : e.code === "Space"
        ? "Space"
        : e.code.match(/^(?:Key|Digit)(.)$/)?.[1];
  const held = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Win"];
  // Alone, or only with Shift, they're for writing. Except F1 to F12.
  if (!key || !(e.ctrlKey || e.altKey || e.metaKey || /^F\d/.test(key))) return null;
  return [...held, key].filter(Boolean).join("+");
}

function ShortcutRow({
  label,
  value,
  onChange,
}: {
  label: string;
  value: string;
  onChange: (keys: string) => void;
}) {
  const [listening, setListening] = useState(false);
  const onKeyDown = (e: KeyboardEvent) => {
    if (!listening || e.key === "Tab") return;
    e.preventDefault();
    // Escape also closes the page.
    e.stopPropagation();
    const keys = shortcutFrom(e);
    if (keys) onChange(keys);
    if (keys || e.key === "Escape") setListening(false);
  };
  return (
    <Row label={label}>
      <Button
        size="sm"
        aria-label={`${label}: ${listening ? t.shortcutPress : value || t.shortcutSet}`}
        className={cx("tabular-nums", listening && "ring-2 ring-accent")}
        onClick={() => setListening(true)}
        onKeyDown={onKeyDown}
        onBlur={() => setListening(false)}
      >
        {listening ? t.shortcutPress : value || t.shortcutSet}
      </Button>
      {value && !listening && (
        <IconButton label={t.shortcutClear(label)} className="-mr-2 h-7 w-7" onClick={() => onChange("")}>
          <X size={14} />
        </IconButton>
      )}
    </Row>
  );
}

/** What Windows calls a driver whose signature it doesn't take. */
const UNSIGNED_DRIVER = 52;

/** The parts that go inside Windows, and the shortcuts that work in any app. */
export function ExtrasPage({ snapshot, notice, dispatch, back }: PageProps) {
  const { audio, device } = snapshot;
  const parts = snapshot.windows_components;
  const keys = snapshot.config.hotkeys ?? { toggle_popover: "", cycle_mode: "" };
  const setKeys = (change: Partial<typeof keys>) =>
    dispatch({ action: "set_hotkeys", hotkeys: { ...keys, ...change } });
  // It goes in the headphones' own output, which is there while they're connected.
  const hasOutput = Boolean(device?.connected && audio.sink_name);
  const part = (label: string, detail: string, there: boolean, what: string, ready = true) => (
    <Row label={label} detail={detail}>
      <Button
        variant={there ? "plain" : "secondary"}
        size="sm"
        aria-label={`${there ? t.remove : t.install}: ${label}`}
        disabled={!there && !ready}
        onClick={() => dispatch({ action: `${there ? "uninstall" : "install"}_windows_${what}` })}
      >
        {there ? t.remove : t.install}
      </Button>
    </Row>
  );
  const driver = parts && (parts.kmdf_available || parts.kmdf_installed);
  const sound = parts && (parts.apo_available || parts.apo_installed);
  const driverDetail = (now: NonNullable<typeof parts>) => {
    if (now.driver === "working") return t.working;
    if (now.driver === "stopped") {
      return now.driver_problem === UNSIGNED_DRIVER ? t.driverStates.unsigned : t.driverStopped(now.driver_problem);
    }
    if (now.driver !== "missing") return t.driverStates[now.driver];
    if (now.driver_block) return t.driverBlocks[now.driver_block];
    return now.driver_error ? t.driverFailed(now.driver_error) : t.driverDetail;
  };
  return (
    <Page title={t.extras} back={back} notice={notice}>
      {parts && (driver || sound) && (
        <section className="flex flex-col gap-1.5">
          <Group title={t.extrasTitle}>
            {driver &&
              part(
                t.driver,
                driverDetail(parts),
                parts.kmdf_installed,
                "driver",
                !parts.driver_block
              )}
            {sound &&
              part(
                t.soundPart,
                parts.apo_attached
                  ? t.working
                  : hasOutput || parts.apo_installed
                    ? t.soundPartDetail
                    : t.soundPartConnect,
                parts.apo_installed,
                "apo",
                hasOutput
              )}
          </Group>
          <p className="m-0 px-1 text-small text-fg-2">{t.extrasHint}</p>
        </section>
      )}
      <section className="flex flex-col gap-1.5">
        <Group title={t.shortcuts}>
          <ShortcutRow
            label={t.shortcutOpen}
            value={keys.toggle_popover}
            onChange={(toggle_popover) => setKeys({ toggle_popover })}
          />
          {snapshot.features.controls && (
            <ShortcutRow
              label={t.shortcutMode}
              value={keys.cycle_mode}
              onChange={(cycle_mode) => setKeys({ cycle_mode })}
            />
          )}
        </Group>
        <p className="m-0 px-1 text-small text-fg-2">{t.shortcutsHint}</p>
      </section>
    </Page>
  );
}

/** For testing, for games and for bug reports. */
export function AdvancedPage({ snapshot, notice, dispatch, go, back }: PageProps) {
  const { device, aap, audio, config, features } = snapshot;
  const ready = isReady(snapshot);
  const { imu } = aap;
  const angles = [imu.yaw_deg, imu.pitch_deg, imu.roll_deg].map((deg) => `${deg.toFixed(0)}°`);
  // Their microphone already works in stereo: then it's only for who had it off.
  const asksStereo = features.codec && (!audio.stereo_mic || audio.autoswitch_headset);
  const codecs = features.codec && audio.codecs.length > 1;

  return (
    <Page title={t.advanced} back={back} notice={notice}>
      {(codecs || asksStereo) && (
        <Group title={t.sound}>
          {codecs && (
            <Row label={t.codec}>
              <Segmented
                label={t.codec}
                className="min-w-[132px]"
                options={audio.codecs.map((c) => ({ value: c.profile, label: c.label }))}
                value={audio.active_profile}
                onChange={(profile) => dispatch({ action: "set_codec", profile })}
              />
            </Row>
          )}
          {asksStereo && (
            <Toggle
              label={t.keepStereo}
              detail={t.keepStereoDetail}
              checked={!audio.autoswitch_headset}
              onChange={(enabled) => dispatch({ action: "set_anti_hfp", enabled })}
            />
          )}
        </Group>
      )}
      {features.controls && device?.capabilities.has_head_tracking && (
        <Group>
          <Toggle
            label={t.headTracking}
            detail={
              !imu.enabled ? (
                t.headTrackingDetail
              ) : imu.missing ? (
                t.headTrackingMissing
              ) : imu.seq > 0 ? (
                <span className="tabular-nums">{angles.join("  ·  ")}</span>
              ) : (
                t.headTrackingWaiting
              )
            }
            checked={imu.enabled}
            disabled={!ready}
            onChange={(enabled) => dispatch({ action: "set_head_tracking", enabled })}
          />
          {imu.enabled && (
            <Toggle
              label={t.openTrack}
              detail={config.opentrack_target}
              checked={imu.opentrack_enabled}
              onChange={(enabled) =>
                dispatch({ action: "set_open_track", enabled, target: config.opentrack_target })
              }
            />
          )}
        </Group>
      )}
      <Group title={t.about}>
        <Row label={t.version} badge={features.beta && <Tag>Beta</Tag>}>
          <Value>{pkg.version}</Value>
        </Row>
        <Row label={t.sourceCode} onClick={() => openProjectPage("home")} chevron>
          <Value>GitHub</Value>
        </Row>
        <Row label={t.diagnostics} onClick={() => go("diagnostics")} chevron />
      </Group>
    </Page>
  );
}

/* ── Press and hold ──────────────────────────────────── */

/** Each mode's bit, and how they come. */
const PRESS_MODES = [
  [MODE_OFF, 0x01],
  [MODE_ANC, 0x02],
  [MODE_TRANSPARENCY, 0x04],
  [MODE_ADAPTIVE, 0x08],
] as const;
const USUAL_PRESS_MODES = 0x0e;

export function PressHoldPage({ snapshot, notice, dispatch, back }: PageProps) {
  const { config, device } = snapshot;
  const names = {
    [MODE_OFF]: t.off,
    [MODE_ANC]: t.cancellation,
    [MODE_TRANSPARENCY]: t.transparency,
    [MODE_ADAPTIVE]: t.adaptive,
  };
  const modes = PRESS_MODES.filter(([mode]) => mode !== MODE_ADAPTIVE || device?.capabilities.has_adaptive);
  const mask =
    ((device && config.press_modes?.[device.mac]) || USUAL_PRESS_MODES) &
    modes.reduce((all, [, bit]) => all | bit, 0);
  const chosen = modes.filter(([, bit]) => mask & bit).length;
  return (
    <Page title={t.pressAndHold} back={back} notice={notice}>
      <section className="flex flex-col gap-1.5">
        <Group title={t.pressSwitches}>
          {modes.map(([mode, bit]) => {
            const on = Boolean(mask & bit);
            return (
              <Toggle
                key={mode}
                label={names[mode]}
                checked={on}
                disabled={!isReady(snapshot) || (on && chosen <= 2)}
                onChange={() => dispatch({ action: "set_press_modes", mask: mask ^ bit })}
              />
            );
          })}
        </Group>
        <p className="m-0 px-1 text-small text-fg-2">{t.pressSwitchesHint}</p>
      </section>
    </Page>
  );
}

/* ── Sharing with an iPhone ──────────────────────────── */

export function SharingPage({ snapshot, notice, dispatch, back }: PageProps) {
  const { features, aap, device } = snapshot;
  const [busy, setBusy] = useState<"" | "set_sharing" | "pair_again">("");
  const on = Boolean(features.sharing);
  const run = async (action: "set_sharing" | "pair_again", args = {}) => {
    setBusy(action);
    await dispatch({ action, ...args });
    setBusy("");
  };
  const others = device?.connected ? aap.sharing.others : 0;
  return (
    <Page title={t.sharing} back={back} notice={notice}>
      <p className="m-0 px-1 text-body text-fg-2">{t.sharingIntro}</p>
      <Group>
        <Row label={t.sharingSwitch} detail={busy === "set_sharing" ? t.sharingChanging : t.sharingSwitchDetail}>
          <Switch
            label={t.sharingSwitch}
            checked={on}
            disabled={busy !== ""}
            onChange={(enabled) => run("set_sharing", { enabled })}
          />
        </Row>
      </Group>
      {on && others > 0 && (
        <p role="status" className="m-0 flex items-center gap-2 px-1 text-body text-fg">
          <Check size={15} className="shrink-0 text-ok" aria-hidden />
          {t.sharingWorks}
        </p>
      )}
      {on && others === 0 && (
        <Group title={t.pairAgain}>
          <div className="flex flex-col gap-3 p-3">
            <p className="m-0 text-body text-fg-2">{t.pairAgainWhy}</p>
            <ol className="m-0 flex list-decimal flex-col gap-1.5 pl-5 text-body text-fg marker:text-fg-3">
              {t.pairAgainSteps.map((step) => (
                <li key={step}>{step}</li>
              ))}
            </ol>
            <Button
              variant="primary"
              size="lg"
              disabled={busy !== "" || !device}
              onClick={() => run("pair_again")}
            >
              {busy === "pair_again" ? t.pairAgainLooking : t.pairAgain}
            </Button>
          </div>
        </Group>
      )}
      <p className="m-0 px-1 text-small text-fg-2">{t.sharingSideEffect}</p>
    </Page>
  );
}

/* ── Custom transparency ─────────────────────────────── */

const EAR_DEFAULT: TransparencyEar = {
  amplification: 0,
  tone: 0,
  conversation_boost: false,
  noise_reduction: 0,
};

function EarSliders({
  title,
  ear,
  disabled,
  onChange,
}: {
  title?: string;
  ear: TransparencyEar;
  disabled: boolean;
  onChange: (change: Partial<TransparencyEar>) => void;
}) {
  const sliders = [
    ["amplification", t.worldVolume, t.quieter, t.louder, -1],
    ["tone", t.tone, t.darker, t.brighter, -1],
    ["noise_reduction", t.lessBackground, t.none, t.most, 0],
  ] as const;
  return (
    <Group title={title}>
      {sliders.map(([key, label, low, high, min]) => (
        <div key={key} className={cx("flex flex-col gap-1 px-3 py-2", disabled && "opacity-40")}>
          <span className="text-body text-fg">{label}</span>
          <div className="flex items-center gap-3">
            <span className="w-14 shrink-0 text-small text-fg-2">{low}</span>
            <Slider
              label={title ? `${label}, ${title}` : label}
              bipolar={min < 0}
              min={min}
              max={1}
              step={0.05}
              value={ear[key]}
              disabled={disabled}
              onChange={(v) => onChange({ [key]: v })}
            />
            <span className="w-14 shrink-0 text-right text-small text-fg-2">{high}</span>
          </div>
        </div>
      ))}
    </Group>
  );
}

export function TransparencyPage({ snapshot, notice, dispatch, go, back }: PageProps) {
  const { features, device, aap } = snapshot;
  const [value, setValue] = useState<Transparency | null>(null);
  const [failed, setFailed] = useState(false);
  const [apart, setApart] = useState(false);
  const waiting = useRef<number | null>(null);
  const shared = Boolean(features.sharing);

  const load = async () => {
    setFailed(false);
    const { transparency } = await dispatch({ action: "get_transparency" }, { quiet: true });
    if (!transparency) return setFailed(true);
    setValue(transparency);
    const { left, right } = transparency;
    setApart((["amplification", "tone", "noise_reduction"] as const).some((k) => left[k] !== right[k]));
  };
  useEffect(() => {
    if (shared) load();
    return () => {
      if (waiting.current) clearTimeout(waiting.current);
    };
  }, [shared, device?.mac]);

  /** Shows the change at once, and sends it when the slider rests. */
  const change = (next: Transparency) => {
    setValue(next);
    if (waiting.current) clearTimeout(waiting.current);
    waiting.current = window.setTimeout(async () => {
      waiting.current = null;
      const { transparency } = await dispatch({ action: "set_transparency", config: next });
      // What the headphones kept, unless there's something newer to send.
      if (!waiting.current) transparency ? setValue(transparency) : load();
    }, 250);
  };
  const both = (part: Partial<TransparencyEar>) =>
    value && change({ ...value, left: { ...value.left, ...part }, right: { ...value.right, ...part } });

  if (!shared) {
    return (
      <Page title={t.customTransparency} back={back} notice={notice}>
        <p className="m-0 px-1 text-body text-fg-2">{t.transparencyNeedsSharing}</p>
        <Button variant="primary" size="lg" onClick={() => go("sharing")}>
          {t.sharing}
        </Button>
      </Page>
    );
  }
  if (!value) {
    return (
      <Page title={t.customTransparency} back={back} notice={notice}>
        <p role="status" className="m-0 px-1 text-body text-fg-2">
          {failed ? t.transparencyFailed : t.linkOpening}
        </p>
        {failed && (
          <div className="flex gap-2">
            <Button onClick={load}>{t.tryAgain}</Button>
            <Button onClick={() => go("sharing")}>{t.pairAgain}</Button>
          </div>
        )}
      </Page>
    );
  }
  const off = !value.enabled;
  return (
    <Page
      title={t.customTransparency}
      back={back}
      notice={notice}
      action={
        <Button variant="plain" size="sm" className="mr-1" disabled={off} onClick={() => both(EAR_DEFAULT)}>
          {t.reset}
        </Button>
      }
    >
      <Group>
        <Row label={t.customTransparency}>
          <Switch
            label={t.customTransparency}
            checked={value.enabled}
            onChange={(enabled) => change({ ...value, enabled })}
          />
        </Row>
        <Row label={t.conversationBoost} detail={t.conversationBoostDetail} disabled={off}>
          <Switch
            label={t.conversationBoost}
            checked={value.left.conversation_boost && value.right.conversation_boost}
            disabled={off}
            onChange={(on) => both({ conversation_boost: on })}
          />
        </Row>
        <Row label={t.eachEar} disabled={off}>
          <Switch
            label={t.eachEar}
            checked={apart}
            disabled={off}
            onChange={(on) => {
              setApart(on);
              const { amplification, tone, noise_reduction } = value.left;
              if (!on) both({ amplification, tone, noise_reduction });
            }}
          />
        </Row>
      </Group>
      {!off && aap.listening_mode !== MODE_TRANSPARENCY && (
        <div className="flex items-center justify-between gap-3 pl-1">
          <span className="text-small text-fg-2">{t.hearTransparency}</span>
          <Button size="sm" onClick={() => dispatch({ action: "set_mode", mode: MODE_TRANSPARENCY })}>
            {t.turnOn}
          </Button>
        </div>
      )}
      {apart ? (
        (["left", "right"] as const).map((side) => (
          <EarSliders
            key={side}
            title={t[side]}
            ear={value[side]}
            disabled={off}
            onChange={(part) => change({ ...value, [side]: { ...value[side], ...part } })}
          />
        ))
      ) : (
        <EarSliders ear={value.left} disabled={off} onChange={both} />
      )}
    </Page>
  );
}

/* ── Spatial Audio ───────────────────────────────────── */

export function SpatialPage({ snapshot, notice, dispatch, back }: PageProps) {
  const { enabled, follow } = snapshot.config.spatial;
  const follows = snapshot.features.controls && snapshot.device?.capabilities.has_head_tracking;
  return (
    <Page title={t.spatial} back={back} notice={notice}>
      <Group>
        <Toggle
          label={t.spatial}
          detail={t.spatialDetail}
          checked={enabled}
          onChange={(enabled) => dispatch({ action: "set_spatial", enabled })}
        />
        {follows && (
          <Toggle
            label={t.followHead}
            detail={enabled && follow && snapshot.aap.imu.missing ? t.headTrackingMissing : t.followHeadDetail}
            checked={follow}
            disabled={!enabled}
            onChange={(follow) => dispatch({ action: "set_spatial", follow })}
          />
        )}
      </Group>
      <p className="m-0 px-1 text-small text-fg-2">{t.spatialHint}</p>
    </Page>
  );
}

/* ── Equalizer ───────────────────────────────────────── */

export function EqPage({ snapshot, notice, dispatch, back }: PageProps) {
  const eq = snapshot.config.eq;
  const set = (next: Partial<typeof eq>) => dispatch({ action: "set_eq", config: { ...eq, ...next } });
  const flat = eq.bands_db.every((db) => db === 0);
  return (
    <Page
      title={t.equalizer}
      back={back}
      notice={notice}
      action={
        <Button
          variant="plain"
          size="sm"
          className="mr-1"
          disabled={!eq.enabled || flat}
          onClick={() => set({ preset: "flat", bands_db: EQ_PRESETS.flat })}
        >
          {t.reset}
        </Button>
      }
    >
      <Group>
        <Row label={t.equalizer}>
          <Switch label={t.equalizer} checked={eq.enabled} onChange={(enabled) => set({ enabled })} />
        </Row>
      </Group>
      <Segmented
        label={t.preset}
        disabled={!eq.enabled}
        options={(Object.keys(EQ_PRESETS) as (keyof typeof EQ_PRESETS)[]).map((id) => ({
          value: id as EqPreset,
          label: presetLabel(id),
        }))}
        value={eq.preset}
        onChange={(id) => set({ preset: id, bands_db: EQ_PRESETS[id as keyof typeof EQ_PRESETS] })}
      />
      <Group>
        {EQ_FREQS.map((freq, idx) => {
          const db = eq.bands_db[idx];
          return (
            <div key={freq} className="flex h-10 items-center gap-3 px-3">
              <span className="w-12 shrink-0 text-small text-fg-2">{freq}</span>
              <Slider
                label={t.gain(freq)}
                bipolar
                min={-8}
                max={8}
                step={0.5}
                value={db}
                disabled={!eq.enabled}
                onChange={(v) => {
                  const bands = [...eq.bands_db] as Bands;
                  bands[idx] = v;
                  set({ preset: "custom", bands_db: bands });
                }}
              />
              <span className="w-12 shrink-0 text-right text-small text-fg-2 tabular-nums">
                {db > 0 ? "+" : db < 0 ? "−" : ""}
                {Math.abs(db).toFixed(1)} dB
              </span>
            </div>
          );
        })}
      </Group>
    </Page>
  );
}

/* ── Diagnostics ─────────────────────────────────────── */

export function DiagnosticsPage({ snapshot, notice, back }: PageProps) {
  const { aap, device, packet_log } = snapshot;
  const [copied, setCopied] = useState(false);
  const row = (label: string, value?: string | null) => (
    <Row label={label}>
      <span className="max-w-[190px] select-text truncate font-mono text-small text-fg-2">
        {value || "—"}
      </span>
    </Row>
  );
  return (
    <Page title={t.diagnostics} back={back} notice={notice}>
      <section className="flex flex-col gap-2">
        <div className="grid grid-cols-2 gap-2">
          <Button
            className="px-2"
            onClick={async () => {
              await navigator.clipboard?.writeText(buildReport(snapshot));
              setCopied(true);
              window.setTimeout(() => setCopied(false), 1500);
            }}
          >
            {copied ? t.copied : t.copyReport}
          </Button>
          <Button className="px-2" onClick={() => openProjectPage("issues")}>
            {t.reportProblem}
          </Button>
        </div>
        <p className="m-0 px-1 text-small text-fg-2">{t.reportPrivacy}</p>
      </section>
      <Group title={t.connection}>
        {row(t.transport, TRANSPORT[snapshot.driver_status])}
        {row(t.platform, snapshot.platform)}
        {row(t.address, device?.mac)}
        {aap.last_error && row(t.lastError, aap.last_error)}
      </Group>
      <Group title={t.device}>
        {row(t.productId, device?.product_id)}
        {row(t.model, aap.model_number)}
        {row(t.firmware, aap.firmware)}
        {row(t.serial, aap.serial)}
      </Group>
      {snapshot.features.controls && (
        <section className="flex flex-col gap-1.5">
          <h3 className="m-0 px-1 text-small font-medium text-fg-2">{t.packets}</h3>
          <pre className="scroll m-0 max-h-48 select-text overflow-auto rounded-group bg-raised p-3 font-mono text-small leading-5 text-fg-2">
            {packet_log.length ? packet_log.join("\n") : t.noPackets}
          </pre>
        </section>
      )}
    </Page>
  );
}
