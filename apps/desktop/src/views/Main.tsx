import { AnimatePresence, motion } from "framer-motion";
import { Check, ChevronDown, Mic, MicOff, Settings, Volume1, Volume2, VolumeX, X } from "lucide-react";
import { ReactNode, useEffect, useRef, useState } from "react";
import { artFamily } from "../components/DeviceArt";
import { HeartCard } from "../components/HeartCard";
import { Hero } from "../components/Hero";
import { ModeIcon } from "../components/ModeIcon";
import { Button, IconButton, Segmented, Slider, Tag, cx, ease } from "../components/ui";
import { t } from "../lib/i18n";
import { askedHowItGoes, asksHowItGoes } from "../lib/report";
import { openBluetoothSettings, openDeviceForm, openProjectPage } from "../lib/system";
import { useUpdate } from "../lib/updates";
import {
  BTDevice,
  CommandResult,
  MODE_ADAPTIVE,
  MODE_ANC,
  MODE_OFF,
  MODE_TRANSPARENCY,
  MicTestProgress,
  StateSnapshot,
} from "../types/podstudio";

type Dispatch = (cmd: Record<string, unknown>) => Promise<CommandResult>;

export function shortName(model = ""): string {
  if (/beats/i.test(model)) return "Beats";
  if (model.startsWith("AirPods")) return "AirPods";
  return t.headphones;
}

/* ── Device menu ─────────────────────────────────────── */

function DeviceMenu({
  devices,
  current,
  onSelect,
  onClose,
}: {
  devices: BTDevice[];
  current: BTDevice | null;
  onSelect: (mac: string) => void;
  onClose: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const onDown = (e: PointerEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) onClose();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopImmediatePropagation();
        onClose();
      }
    };
    document.addEventListener("pointerdown", onDown);
    window.addEventListener("keydown", onKey, true);
    return () => {
      document.removeEventListener("pointerdown", onDown);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [onClose]);

  return (
    <motion.div
      ref={ref}
      role="menu"
      initial={{ opacity: 0, y: -4 }}
      animate={{ opacity: 1, y: 0 }}
      exit={{ opacity: 0, y: -4 }}
      transition={{ duration: 0.12 }}
      className="absolute left-0 top-full z-30 mt-1 flex w-[248px] flex-col rounded-group border border-edge p-1 shadow-[var(--shadow-menu)]"
      style={{ background: "var(--c-menu)" }}
    >
      {devices.map((d) => {
        const isCurrent = d.mac === current?.mac;
        return (
          <button
            key={d.mac}
            type="button"
            role="menuitemradio"
            aria-checked={isCurrent}
            onClick={() => {
              onClose();
              if (!isCurrent) onSelect(d.mac);
            }}
            className="flex items-center gap-2 rounded-control border-0 bg-transparent px-2.5 py-1.5 text-left hover:bg-fill"
          >
            <span className="flex min-w-0 flex-1 flex-col">
              <span className="truncate text-body text-fg">{d.name}</span>
              <span className="truncate text-small text-fg-2">{d.model_name}</span>
            </span>
            {isCurrent && <Check size={14} className="shrink-0 text-fg" aria-hidden />}
          </button>
        );
      })}
    </motion.div>
  );
}

/* ── Pieces ──────────────────────────────────────────── */

/** A line of text that opens and closes with its height. */
function Reveal({ show, children }: { show: boolean; children: ReactNode }) {
  return (
    <AnimatePresence initial={false}>
      {show && (
        <motion.div
          initial={{ height: 0, opacity: 0 }}
          animate={{ height: "auto", opacity: 1 }}
          exit={{ height: 0, opacity: 0 }}
          transition={ease}
          className="overflow-hidden"
        >
          {children}
        </motion.div>
      )}
    </AnimatePresence>
  );
}

function NoiseControl({ snapshot, dispatch }: { snapshot: StateSnapshot; dispatch: Dispatch }) {
  const { device, aap } = snapshot;
  const caps = device!.capabilities;
  const ready = aap.aap_connected;
  const options = [
    { value: MODE_OFF, label: t.off },
    { value: MODE_ANC, label: t.cancellation },
    ...(caps.has_transparency ? [{ value: MODE_TRANSPARENCY, label: t.transparency }] : []),
    ...(caps.has_adaptive ? [{ value: MODE_ADAPTIVE, label: t.adaptive }] : []),
  ].map((o) => ({ ...o, icon: <ModeIcon mode={o.value} /> }));

  return (
    <div>
      <Segmented
        label={t.noiseControl}
        size="lg"
        options={options}
        value={aap.listening_mode}
        disabled={!ready}
        onChange={(mode) => dispatch({ action: "set_mode", mode })}
      />
      <Reveal show={ready && aap.listening_mode === MODE_ADAPTIVE}>
        <div className="flex items-center gap-3 px-1 pt-2">
          <span className="shrink-0 text-small text-fg-2">{t.lessNoise}</span>
          <Slider
            label={t.adaptiveLevel}
            value={aap.auto_anc_strength}
            onChange={(value) => dispatch({ action: "set_adaptive_strength", value })}
          />
          <span className="shrink-0 text-small text-fg-2">{t.moreNoise}</span>
        </div>
      </Reveal>
    </div>
  );
}

/** Shown while the headphones play but their settings can't be read. */
function LinkStatus({ failed, dispatch }: { failed: boolean; dispatch: Dispatch }) {
  return (
    <div className="flex min-h-7 items-center justify-between gap-3 px-1">
      <span className="text-small text-fg-2">{failed ? t.linkFailed : t.linkOpening}</span>
      {failed && (
        <Button
          variant="plain"
          size="sm"
          onClick={() => dispatch({ action: "refresh" })}
        >
          {t.tryAgain}
        </Button>
      )}
    </div>
  );
}

/** Something to say that can wait: one at a time, below everything, until it's closed. */
function News({ snapshot }: { snapshot: StateSnapshot }) {
  const { device, config } = snapshot;
  const update = useUpdate(config.check_updates);
  const [asks, setAsks] = useState(false);
  const due = asksHowItGoes(snapshot);
  useEffect(() => setAsks(due), [due, device?.product_id]);

  const done = () => {
    if (device) askedHowItGoes(device);
    setAsks(false);
  };
  const news = update.version
    ? {
        text: t.updateOut(update.version),
        action: t.seeUpdate,
        act: () => openProjectPage("latest"),
        close: update.close,
      }
    : asks && device
      ? {
          text: t.howIsIt(device.model_name),
          action: t.tell,
          act: () => {
            openDeviceForm(snapshot);
            done();
          },
          close: done,
        }
      : null;

  return (
    <Reveal show={news !== null}>
      {news && (
        <div className="flex items-center gap-1 pl-1">
          <span className="min-w-0 flex-1 text-small text-fg-2">{news.text}</span>
          <Button variant="plain" size="sm" onClick={news.act}>
            {news.action}
          </Button>
          <IconButton label={t.close} onClick={news.close} className="-mr-1.5">
            <X size={14} />
          </IconButton>
        </div>
      )}
    </Reveal>
  );
}

function SoundCard({
  snapshot,
  micTest,
  dispatch,
  runMicTest,
}: {
  snapshot: StateSnapshot;
  micTest: MicTestProgress;
  dispatch: Dispatch;
  runMicTest: () => void;
}) {
  const { audio, device, features } = snapshot;
  const volume = audio.muted ? 0 : audio.volume_pct;
  const VolumeIcon = volume === 0 ? VolumeX : volume < 50 ? Volume1 : Volume2;
  const onHeadphones = audio.mic_on_headphones;
  const testing = micTest.phase === "recording" || micTest.phase === "playing";
  const failed = micTest.phase === "error";

  return (
    <div className="card flex flex-col gap-1.5 py-2 pl-2 pr-3">
      <div className="flex items-center gap-2">
        <IconButton
          label={audio.muted ? t.unmute : t.mute}
          onClick={() => dispatch({ action: "toggle_mute" })}
        >
          <VolumeIcon size={16} />
        </IconButton>
        <Slider
          label={t.volume}
          value={volume}
          onChange={(value) => dispatch({ action: "set_volume", value })}
        />
        <span className="w-7 shrink-0 text-right text-small text-fg-2 tabular-nums">{volume}</span>
      </div>

      {features.microphone && (
        <>
          <div className="flex items-center gap-2">
            <IconButton
              label={audio.mic_muted ? t.unmuteMic : t.muteMic}
              tone={audio.mic_muted ? "danger" : "default"}
              onClick={() => dispatch({ action: "toggle_mic_mute" })}
            >
              {audio.mic_muted ? <MicOff size={16} /> : <Mic size={16} />}
            </IconButton>
            <Segmented
              label={t.microphone}
              className="min-w-0 flex-1"
              options={[
                { value: "laptop", label: t.thisComputer },
                { value: "airpods", label: shortName(device?.model_name) },
              ]}
              value={onHeadphones ? "airpods" : "laptop"}
              onChange={(target) => dispatch({ action: "set_mic_target", target })}
            />
            <Button
              size="sm"
              aria-label={t.testMic}
              onClick={runMicTest}
              disabled={testing}
            >
              {t.test}
            </Button>
          </div>

          <Reveal show={testing || failed || onHeadphones}>
            <div className="min-h-5 pb-0.5 pl-10" role="status">
              {testing ? (
                <div className="flex h-5 items-center gap-3">
                  <div className="h-1 flex-1 overflow-hidden rounded-full bg-fill-2">
                    <div
                      className={cx(
                        "h-full rounded-full transition-[width] duration-75",
                        micTest.level > 0.85 ? "bg-bad" : "bg-fg"
                      )}
                      style={{ width: `${Math.round(micTest.level * 100)}%` }}
                    />
                  </div>
                  <span className="shrink-0 text-small text-fg-2">
                    {micTest.phase === "recording" ? t.recording : t.playing}
                  </span>
                </div>
              ) : (
                <p className={cx("m-0 text-small", failed ? "text-bad" : "text-fg-2")}>
                  {failed ? t.micFailed : audio.stereo_mic ? t.micStereo : t.micQuality}
                </p>
              )}
            </div>
          </Reveal>
        </>
      )}
    </div>
  );
}

function ConnectPanel({ snapshot, dispatch }: { snapshot: StateSnapshot; dispatch: Dispatch }) {
  const { device, features } = snapshot;
  const [busy, setBusy] = useState(false);

  if (!device || !features.connect) {
    return (
      <div className="flex flex-col gap-3">
        <Button variant="primary" size="lg" onClick={openBluetoothSettings}>
          {t.openBluetooth}
        </Button>
        {device && <p className="m-0 text-center text-small text-fg-2">{t.connectInSystem}</p>}
      </div>
    );
  }
  return (
    <div className="flex flex-col gap-3">
      <Button
        variant="primary"
        size="lg"
        disabled={busy}
        onClick={async () => {
          setBusy(true);
          await dispatch({ action: "connect", mac: device.mac });
          setBusy(false);
        }}
      >
        {busy ? t.connecting : t.connect}
      </Button>
      <p className="m-0 text-center text-small text-fg-2">
        {t.connectHint(shortName(device.model_name))}
      </p>
    </div>
  );
}

/** Without Bluetooth LE the case can't say its level when it opens. */
function LowEnergyNotice({ dispatch }: { dispatch: Dispatch }) {
  const [busy, setBusy] = useState(false);
  return (
    <div className="flex items-center justify-between gap-3 rounded-control bg-fill py-2 pl-3 pr-2">
      <p className="m-0 text-small text-fg-2">{t.leOff}</p>
      <Button
        size="sm"
        title={t.leHint}
        disabled={busy}
        onClick={async () => {
          setBusy(true);
          await dispatch({ action: "enable_low_energy" });
          setBusy(false);
        }}
      >
        {busy ? t.leTurningOn : t.leOn}
      </Button>
    </div>
  );
}

/* ── Main view ───────────────────────────────────────── */

export function MainView({
  snapshot,
  micTest,
  notice,
  dispatch,
  runMicTest,
  onOpenSettings,
  onOpenExtras,
}: {
  snapshot: StateSnapshot;
  micTest: MicTestProgress;
  notice: string;
  dispatch: Dispatch;
  runMicTest: () => void;
  onOpenSettings: () => void;
  onOpenExtras: () => void;
}) {
  const { device, devices, aap, audio, features } = snapshot;
  const [menuOpen, setMenuOpen] = useState(false);
  const connected = Boolean(device?.connected);

  const subtitle = !device
    ? null
    : !connected
      ? t.notConnected
      : aap.speaking_detected
        ? t.speaking
        : aap.sharing.busy
          ? aap.sharing.call
            ? t.elsewhereCall
            : t.elsewhere
        : device.name === device.model_name
          ? t.connected
          : device.model_name;

  return (
    <div className="flex flex-col gap-4 p-4">
      <header className="flex items-start gap-2">
        <div className="relative min-w-0 flex-1">
          {device && devices.length > 1 ? (
            <button
              type="button"
              aria-haspopup="menu"
              aria-expanded={menuOpen}
              onClick={() => setMenuOpen((v) => !v)}
              className="-mx-1.5 flex max-w-full items-center gap-1 rounded-control border-0 bg-transparent px-1.5 py-0.5 hover:bg-fill"
            >
              <span className="truncate text-title font-semibold text-fg">{device.name}</span>
              <ChevronDown size={14} className="shrink-0 text-fg-3" aria-hidden />
            </button>
          ) : (
            <h1 className="m-0 truncate py-0.5 text-title font-semibold text-fg">
              {device?.name ?? "PodStudio"}
            </h1>
          )}
          {subtitle && (
            <div className="flex items-center gap-1.5 text-small">
              <span className="truncate text-fg-2">{subtitle}</span>
              {connected && features.connect && (
                <button
                  type="button"
                  onClick={() => dispatch({ action: "disconnect", mac: device?.mac ?? null })}
                  className="-my-1 shrink-0 rounded-control border-0 bg-transparent px-1.5 py-1 text-small font-medium text-accent hover:bg-fill"
                >
                  {t.disconnect}
                </button>
              )}
            </div>
          )}
          <AnimatePresence>
            {menuOpen && (
              <DeviceMenu
                devices={devices}
                current={device}
                onClose={() => setMenuOpen(false)}
                onSelect={(mac) => dispatch({ action: "select_device", mac })}
              />
            )}
          </AnimatePresence>
        </div>
        {features.beta && (
          <span className="mt-1.5 flex">
            <Tag>Beta</Tag>
          </span>
        )}
        <IconButton label={t.settings} onClick={onOpenSettings} className="-mr-1.5 -mt-0.5">
          <Settings size={16} />
        </IconButton>
      </header>

      {device ? (
        <Hero
          family={artFamily(device.product_id, device.asset_key)}
          live={connected}
          pieces={[
            { part: "left", label: t.left, info: aap.left },
            { part: "case", label: t.case, info: aap.case },
            { part: "right", label: t.right, info: aap.right },
          ]}
          className="pb-1 pt-2"
        />
      ) : (
        <div className="flex flex-col gap-1 py-3 text-center">
          <p className="m-0 text-body font-medium text-fg">{t.noHeadphones}</p>
          <p className="m-0 text-small text-fg-2">{t.noHeadphonesHint}</p>
        </div>
      )}

      {features.can_enable_nearby && device?.capabilities.has_case_battery && !aap.case.available && (
        <LowEnergyNotice dispatch={dispatch} />
      )}

      {connected ? (
        <div className="flex flex-col gap-3">
          {features.controls && device!.capabilities.has_anc && (
            <NoiseControl snapshot={snapshot} dispatch={dispatch} />
          )}
          {features.controls && !aap.aap_connected && (
            <LinkStatus failed={Boolean(aap.last_error)} dispatch={dispatch} />
          )}
          <SoundCard
            snapshot={snapshot}
            micTest={micTest}
            dispatch={dispatch}
            runMicTest={runMicTest}
          />
          {features.controls && aap.aap_connected && device!.capabilities.has_heart_rate && (
            <HeartCard
              heart={aap.heart}
              onChange={(enabled) => dispatch({ action: "set_heart_rate", enabled })}
            />
          )}
          {!audio.is_default_sink && audio.sink_name && (
            <div className="flex items-center justify-between gap-3 pl-1">
              <span className="text-small text-fg-2">{t.otherOutput}</span>
              <Button
                variant="plain"
                size="sm"
                onClick={() => dispatch({ action: "set_default_sink" })}
              >
                {t.useDevice(shortName(device?.model_name))}
              </Button>
            </div>
          )}
          {!features.controls && device!.capabilities.has_anc && (
            <div className="flex min-h-7 items-center justify-between gap-3 pl-1">
              <span className="text-small text-fg-2">
                {snapshot.windows_components?.kmdf_available ? t.windowsLimits : t.windowsLimitsNone}
              </span>
              {snapshot.windows_components?.kmdf_available && (
                <Button variant="plain" size="sm" onClick={onOpenExtras}>
                  {t.seeHow}
                </Button>
              )}
            </div>
          )}
        </div>
      ) : (
        <ConnectPanel snapshot={snapshot} dispatch={dispatch} />
      )}

      <News snapshot={snapshot} />

      <AnimatePresence>
        {notice && (
          <motion.p
            role="alert"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={ease}
            className="-mt-1 mb-0 text-center text-small text-bad"
          >
            {notice}
          </motion.p>
        )}
      </AnimatePresence>
    </div>
  );
}
