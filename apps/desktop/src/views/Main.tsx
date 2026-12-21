import { AnimatePresence, motion } from "framer-motion";
import { Check, ChevronDown, Mic, MicOff, Settings, Volume1, Volume2, VolumeX } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { artFamily } from "../components/DeviceArt";
import { Hero } from "../components/Hero";
import { ModeIcon } from "../components/ModeIcon";
import { Button, IconButton, Segmented, Slider, cx, ease } from "../components/ui";
import {
  BTDevice,
  MODE_ADAPTIVE,
  MODE_ANC,
  MODE_OFF,
  MODE_TRANSPARENCY,
  MicTestProgress,
  StateSnapshot,
} from "../types/podstudio";

type Dispatch = (cmd: Record<string, unknown>) => void;

export function shortName(model?: string): string {
  if (!model) return "Headphones";
  if (model.startsWith("Beats")) return "Beats";
  if (model.startsWith("AirPods")) return "AirPods";
  return "Headphones";
}

/* ── Device menu ─────────────────────────────────────── */

function DeviceMenu({
  devices,
  current,
  connected,
  onSelect,
  onToggleConnection,
  onClose,
}: {
  devices: BTDevice[];
  current: BTDevice | null;
  connected: boolean;
  onSelect: (mac: string) => void;
  onToggleConnection: () => void;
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
      {current && (
        <>
          <div className="mx-2 my-1 h-px bg-line" />
          <button
            type="button"
            role="menuitem"
            onClick={() => {
              onClose();
              onToggleConnection();
            }}
            className="rounded-control border-0 bg-transparent px-2.5 py-1.5 text-left text-body text-fg hover:bg-fill"
          >
            {connected ? "Disconnect" : "Connect"}
          </button>
        </>
      )}
    </motion.div>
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
}: {
  snapshot: StateSnapshot;
  micTest: MicTestProgress;
  notice: string;
  dispatch: Dispatch;
  runMicTest: () => void;
  onOpenSettings: () => void;
}) {
  const { device, devices, aap, audio, driver_status } = snapshot;
  const [menuOpen, setMenuOpen] = useState(false);

  const connected = Boolean(device?.connected);
  const caps = device?.capabilities;
  const bleOnly = driver_status === "windows_ble_only";
  const canWrite = connected && aap.aap_connected && !bleOnly;
  const short = shortName(device?.model_name);

  const subtitle = !device
    ? "No headphones paired"
    : !connected
      ? `${device.model_name} · Not connected`
      : aap.speaking_detected
        ? "Conversation detected · volume lowered"
        : device.name === device.model_name
          ? "Connected"
          : device.model_name;

  const modeOptions = [
    { value: MODE_OFF, label: "Off" },
    { value: MODE_ANC, label: "Noise Cancel" },
    ...(caps?.has_transparency !== false ? [{ value: MODE_TRANSPARENCY, label: "Transparency" }] : []),
    ...(caps?.has_adaptive ? [{ value: MODE_ADAPTIVE, label: "Adaptive" }] : []),
  ].map((o) => ({ ...o, icon: <ModeIcon mode={o.value} /> }));

  const volume = audio.muted ? 0 : audio.volume_pct;
  const VolumeIcon = audio.muted || volume === 0 ? VolumeX : volume < 50 ? Volume1 : Volume2;

  const micOnHeadphones = connected && audio.active_profile.toLowerCase().includes("headset");
  const testing = micTest.phase === "recording" || micTest.phase === "playing";

  const pieces = [
    { part: "left" as const, label: "Left", info: aap.left },
    { part: "case" as const, label: "Case", info: aap.case },
    { part: "right" as const, label: "Right", info: aap.right },
  ];

  return (
    <div className="flex flex-col gap-4 p-4">
      {/* Header */}
      <header className="flex items-start gap-2">
        <div className="relative min-w-0 flex-1">
          <button
            type="button"
            aria-haspopup="menu"
            aria-expanded={menuOpen}
            onClick={() => setMenuOpen((v) => !v)}
            disabled={devices.length === 0}
            className="-mx-1.5 flex max-w-full items-center gap-1 rounded-control border-0 bg-transparent px-1.5 py-0.5 hover:bg-fill"
          >
            <span className="truncate text-title font-semibold text-fg">
              {device ? device.name : "PodStudio"}
            </span>
            <ChevronDown size={14} className="shrink-0 text-fg-3" aria-hidden />
          </button>
          <p className="m-0 truncate text-small text-fg-2">{subtitle}</p>
          <AnimatePresence>
            {menuOpen && (
              <DeviceMenu
                devices={devices}
                current={device}
                connected={connected}
                onClose={() => setMenuOpen(false)}
                onSelect={(mac) => dispatch({ action: "select_device", mac })}
                onToggleConnection={() =>
                  dispatch({ action: connected ? "disconnect" : "connect", mac: device?.mac ?? null })
                }
              />
            )}
          </AnimatePresence>
        </div>
        <IconButton label="Settings" onClick={onOpenSettings} className="-mr-1.5 -mt-0.5">
          <Settings size={16} />
        </IconButton>
      </header>

      {/* Hardware & battery */}
      {device && (
        <div className="card px-2 py-3.5">
          <Hero
            family={artFamily(device.product_id, device.asset_key)}
            live={connected}
            mode={caps?.has_anc ? aap.listening_mode : null}
            pieces={pieces}
          />
        </div>
      )}

      {connected ? (
        <div className="flex flex-col gap-3">
          {/* Listening mode */}
          {caps?.has_anc && (
            <div className="flex flex-col gap-2">
              <Segmented
                label="Noise control"
                size="lg"
                strong
                options={modeOptions}
                value={aap.listening_mode}
                disabled={!canWrite}
                onChange={(mode) => dispatch({ action: "set_mode", mode })}
              />
              <AnimatePresence initial={false}>
                {canWrite && aap.listening_mode === MODE_ADAPTIVE && (
                  <motion.div
                    initial={{ height: 0, opacity: 0 }}
                    animate={{ height: "auto", opacity: 1 }}
                    exit={{ height: 0, opacity: 0 }}
                    transition={ease}
                    className="overflow-hidden"
                  >
                    <div className="flex items-center gap-3 px-1 pt-1">
                      <span className="shrink-0 text-small text-fg-2">Less noise</span>
                      <Slider
                        label="Adaptive strength"
                        value={aap.auto_anc_strength}
                        onChange={(value) => dispatch({ action: "set_adaptive_strength", value })}
                      />
                      <span className="shrink-0 text-small text-fg-2">More noise</span>
                    </div>
                  </motion.div>
                )}
              </AnimatePresence>
              {bleOnly && (
                <p className="m-0 px-1 text-small text-fg-2">
                  Mode changes need the PodStudio driver.{" "}
                  <button
                    type="button"
                    onClick={onOpenSettings}
                    className="border-0 bg-transparent p-0 text-small font-medium text-accent"
                  >
                    Learn more
                  </button>
                </p>
              )}
            </div>
          )}

          {/* Output + mic */}
          <div className="card flex flex-col gap-1 px-2 py-1.5">
            <div className="flex items-center gap-2">
              <IconButton
                label={audio.muted ? "Unmute" : "Mute"}
                onClick={() => dispatch({ action: "toggle_mute" })}
              >
                <VolumeIcon size={16} />
              </IconButton>
              <Slider
                label="Volume"
                value={volume}
                onChange={(value) => dispatch({ action: "set_volume", value })}
              />
              <span className="w-8 shrink-0 text-right text-small text-fg-2 tabular-nums">{volume}</span>
            </div>

            <div className="flex items-center gap-2">
              <IconButton
                label={audio.mic_muted ? "Unmute microphone" : "Mute microphone"}
                tone={audio.mic_muted ? "danger" : "default"}
                onClick={() => dispatch({ action: "toggle_mic_mute" })}
              >
                {audio.mic_muted ? <MicOff size={16} /> : <Mic size={16} />}
              </IconButton>
              <Segmented
                label="Microphone"
                className="flex-1"
                options={[
                  { value: "laptop", label: "This device" },
                  { value: "airpods", label: short },
                ]}
                value={micOnHeadphones ? "airpods" : "laptop"}
                onChange={(target) => dispatch({ action: "set_mic_target", target })}
              />
              <button
                type="button"
                onClick={runMicTest}
                disabled={testing}
                className="h-7 w-8 shrink-0 border-0 bg-transparent p-0 text-right text-small font-medium text-accent disabled:text-fg-3"
              >
                Test
              </button>
            </div>

            <AnimatePresence initial={false}>
              {(testing || micOnHeadphones) && (
                <motion.div
                  initial={{ height: 0, opacity: 0 }}
                  animate={{ height: "auto", opacity: 1 }}
                  exit={{ height: 0, opacity: 0 }}
                  transition={ease}
                  className="overflow-hidden pl-10 pr-1"
                >
                  {testing ? (
                    <div className="flex items-center gap-3 py-1">
                      <div className="h-1 flex-1 overflow-hidden rounded-full bg-fill-2">
                        <div
                          className={cx(
                            "h-full rounded-full transition-[width] duration-75",
                            micTest.level > 0.85
                              ? "bg-bad"
                              : micTest.level > 0.6
                                ? "bg-warn"
                                : "bg-fg"
                          )}
                          style={{ width: `${Math.round(micTest.level * 100)}%` }}
                        />
                      </div>
                      <span className="w-[88px] text-right text-small text-fg-2">
                        {micTest.phase === "recording" ? "Recording…" : "Playing back…"}
                      </span>
                    </div>
                  ) : (
                    <p className="m-0 py-1 text-small text-fg-3">
                      Call quality while in use. Music switches to headset mode.
                    </p>
                  )}
                </motion.div>
              )}
            </AnimatePresence>
          </div>

          {!audio.is_default_sink && audio.sink_name && (
            <div className="flex items-center justify-between gap-3 rounded-control bg-fill py-1.5 pl-3 pr-1.5">
              <span className="text-small text-fg-2">Sound is playing on another output</span>
              <Button
                variant="plain"
                className="h-7 px-2 text-small"
                onClick={() => dispatch({ action: "set_default_sink" })}
              >
                Use {short}
              </Button>
            </div>
          )}
        </div>
      ) : (
        <div className="flex flex-col items-center gap-2">
          <Button
            variant="primary"
            className="h-9 w-full"
            disabled={!device}
            onClick={() => dispatch({ action: "connect", mac: device?.mac ?? null })}
          >
            Connect
          </Button>
          <p className="m-0 text-center text-small text-fg-3">
            {device
              ? `Open the case near this computer, or take your ${short} out.`
              : "Pair your headphones in your system's Bluetooth settings first."}
          </p>
        </div>
      )}

      <AnimatePresence>
        {notice && (
          <motion.p
            role="status"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={ease}
            className="-mt-1 mb-0 text-center text-small text-fg-2"
          >
            {notice}
          </motion.p>
        )}
      </AnimatePresence>
    </div>
  );
}
