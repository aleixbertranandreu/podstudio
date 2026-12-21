import { AnimatePresence, motion } from "framer-motion";
import {
  Check,
  ChevronDown,
  ChevronRight,
  Mic,
  MicOff,
  Settings,
  Volume1,
  Volume2,
  VolumeX,
} from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { artFamily } from "../components/DeviceArt";
import { Hero } from "../components/Hero";
import { Button, IconButton, Segmented, Slider, cx, ease } from "../components/ui";
import {
  BTDevice,
  MODE_ADAPTIVE,
  MODE_ANC,
  MODE_OFF,
  MODE_TRANSPARENCY,
  MicTestProgress,
  StateSnapshot,
  codecLabel,
} from "../types/podstudio";

type Dispatch = (cmd: Record<string, unknown>) => void;

export function shortName(model?: string): string {
  if (!model) return "Headphones";
  if (model.startsWith("Beats")) return "Beats";
  if (model.startsWith("AirPods")) return "AirPods";
  return "Headphones";
}

const MODE_LABELS: Record<number, string> = {
  [MODE_OFF]: "Off",
  [MODE_ANC]: "Noise Cancellation",
  [MODE_TRANSPARENCY]: "Transparency",
  [MODE_ADAPTIVE]: "Adaptive",
};

function ModeGlyph({ mode, active }: { mode: number; active: boolean }) {
  const stroke = active ? "var(--c-on-accent, #ffffff)" : "currentColor";
  if (mode === MODE_OFF) {
    return (
      <svg width="20" height="20" viewBox="0 0 20 20" fill="none" aria-hidden>
        <circle cx="10" cy="10" r="6.2" stroke={stroke} strokeWidth="1.65" />
        <circle cx="10" cy="10" r="1.9" fill={stroke} />
      </svg>
    );
  }
  if (mode === MODE_ANC) {
    return (
      <svg width="20" height="20" viewBox="0 0 20 20" fill="none" aria-hidden>
        <circle cx="10" cy="10" r="6.2" stroke={stroke} strokeWidth="1.65" />
        <path d="M7.2 12.8L12.8 7.2" stroke={stroke} strokeWidth="1.65" strokeLinecap="round" />
        <path
          d="M7.8 12.2A3 3 0 0 0 12.2 12.2"
          stroke={stroke}
          strokeWidth="1.25"
          strokeLinecap="round"
        />
      </svg>
    );
  }
  if (mode === MODE_TRANSPARENCY) {
    return (
      <svg width="20" height="20" viewBox="0 0 20 20" fill="none" aria-hidden>
        <circle cx="6.4" cy="10" r="1.8" fill={stroke} />
        <path
          d="M9.6 6.8C11.4 8.5 11.4 11.5 9.6 13.2"
          stroke={stroke}
          strokeWidth="1.6"
          strokeLinecap="round"
        />
        <path
          d="M12.4 4.5C15.3 7.5 15.3 12.5 12.4 15.5"
          stroke={stroke}
          strokeWidth="1.6"
          strokeLinecap="round"
        />
      </svg>
    );
  }
  return (
    <svg width="20" height="20" viewBox="0 0 20 20" fill="none" aria-hidden>
      {[
        [4.8, 7, 13],
        [7.4, 3.8, 16.2],
        [10, 5.8, 14.2],
        [12.6, 3.2, 16.8],
        [15.2, 7, 13],
      ].map(([x, y1, y2], idx) => (
        <line
          key={idx}
          x1={x}
          y1={y1}
          x2={x}
          y2={y2}
          stroke={stroke}
          strokeWidth="1.8"
          strokeLinecap="round"
        />
      ))}
    </svg>
  );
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
      initial={{ opacity: 0, y: -4, scale: 0.98 }}
      animate={{ opacity: 1, y: 0, scale: 1 }}
      exit={{ opacity: 0, y: -4, scale: 0.98 }}
      transition={{ duration: 0.13 }}
      className="absolute left-0 top-full z-30 mt-1 flex w-[248px] flex-col rounded-group border border-edge p-1 shadow-[0_10px_28px_rgba(0,0,0,0.28)]"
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
            {isCurrent && <Check size={14} className="shrink-0 text-accent" aria-hidden />}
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

/* ── Main view (Hybrid Apple Control Center) ─────────── */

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
  const { device, devices, aap, audio, driver_status, entitlements } = snapshot;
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
        : `${device.model_name} · ${codecLabel(audio.active_profile)}`;

  const modeOptions = [
    { value: MODE_OFF, label: "Off" },
    { value: MODE_ANC, label: "ANC" },
    ...(caps?.has_transparency !== false ? [{ value: MODE_TRANSPARENCY, label: "Transparency" }] : []),
    ...(caps?.has_adaptive ? [{ value: MODE_ADAPTIVE, label: "Adaptive" }] : []),
  ];

  const volume = audio.muted ? 0 : audio.volume_pct;
  const VolumeIcon = audio.muted || volume === 0 ? VolumeX : volume < 50 ? Volume1 : Volume2;

  const micOnHeadphones = connected && audio.active_profile.toLowerCase().includes("headset");
  const testing = micTest.phase === "recording" || micTest.phase === "playing";
  const meterColor =
    micTest.level > 0.82 ? "var(--c-bad)" : micTest.level > 0.56 ? "#FFD60A" : "var(--c-ok)";

  const pieces = [
    { part: "left" as const, label: "Left", info: aap.left },
    { part: "case" as const, label: "Case", info: aap.case },
    { part: "right" as const, label: "Right", info: aap.right },
  ];

  const footerStatus =
    entitlements.tier === "trial" && entitlements.trial_days_left !== null
      ? `Trial · ${entitlements.trial_days_left}d left`
      : driver_status === "windows_ble_only"
        ? "BLE Mode"
        : aap.aap_connected
          ? "AAP Live"
          : "Standby";

  return (
    <div className="flex flex-col gap-3 p-3.5">
      {/* Header */}
      <header className="flex items-center gap-2">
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
            {devices.length > 0 && (
              <ChevronDown size={13} className="shrink-0 text-fg-3" aria-hidden />
            )}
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
                  dispatch({
                    action: connected ? "disconnect" : "connect",
                    mac: device?.mac ?? null,
                  })
                }
              />
            )}
          </AnimatePresence>
        </div>

        {device && (
          <motion.button
            type="button"
            whileTap={{ scale: 0.94 }}
            onClick={() =>
              dispatch({
                action: connected ? "disconnect" : "connect",
                mac: device.mac,
              })
            }
            className={cx(
              "h-[26px] shrink-0 rounded-full border-0 px-3 text-small font-medium transition-colors",
              connected
                ? "bg-fill text-fg hover:bg-fill-2"
                : "bg-accent text-on-accent hover:brightness-110"
            )}
          >
            {connected ? "Disconnect" : "Connect"}
          </motion.button>
        )}

        <IconButton label="Settings" onClick={onOpenSettings} className="-mr-1">
          <Settings size={15} />
        </IconButton>
      </header>

      {/* Studio Hardware Hero + Battery Capsules */}
      {device && (
        <div className="py-0.5">
          <Hero
            family={artFamily(device.product_id, device.asset_key)}
            live={connected}
            mode={aap.listening_mode}
            pieces={pieces}
          />
        </div>
      )}

      {connected ? (
        <div className="flex flex-col gap-2.5">
          {/* 1. Apple Control Center Noise Control */}
          {caps?.has_anc && (
            <section className="cc-tile flex flex-col gap-2.5 px-3 py-2.5">
              <div className="flex items-center justify-between">
                <span className="text-small font-semibold text-fg-2">Noise Control</span>
                <span className="text-small font-medium text-fg-2">
                  {(aap.listening_mode && MODE_LABELS[aap.listening_mode]) || "—"}
                </span>
              </div>

              <div
                className="grid gap-1"
                style={{ gridTemplateColumns: `repeat(${modeOptions.length}, minmax(0, 1fr))` }}
              >
                {modeOptions.map((opt) => {
                  const active = canWrite && aap.listening_mode === opt.value;
                  return (
                    <div key={opt.value} className="flex flex-col items-center gap-1.5">
                      <motion.button
                        type="button"
                        disabled={!canWrite}
                        whileTap={canWrite ? { scale: 0.91 } : undefined}
                        whileHover={canWrite ? { scale: 1.04 } : undefined}
                        transition={{ type: "spring", stiffness: 460, damping: 26 }}
                        onClick={() => dispatch({ action: "set_mode", mode: opt.value })}
                        className={cx(
                          "flex h-[42px] w-[42px] items-center justify-center rounded-full border-0 transition-colors disabled:opacity-40",
                          active
                            ? "bg-accent text-on-accent shadow-[0_4px_14px_rgba(10,132,255,0.34)]"
                            : "bg-fill text-fg hover:bg-fill-2"
                        )}
                      >
                        <ModeGlyph mode={opt.value} active={active} />
                      </motion.button>
                      <span
                        className={cx(
                          "text-[10px] transition-colors",
                          !canWrite
                            ? "text-fg-3"
                            : active
                              ? "font-semibold text-fg"
                              : "font-medium text-fg-2"
                        )}
                      >
                        {opt.label}
                      </span>
                    </div>
                  );
                })}
              </div>

              <AnimatePresence initial={false}>
                {canWrite && aap.listening_mode === MODE_ADAPTIVE && (
                  <motion.div
                    initial={{ height: 0, opacity: 0 }}
                    animate={{ height: "auto", opacity: 1 }}
                    exit={{ height: 0, opacity: 0 }}
                    transition={ease}
                    className="overflow-hidden"
                  >
                    <div className="flex items-center gap-2.5 pt-1">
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
                <p className="m-0 text-small text-fg-2">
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
            </section>
          )}

          {/* 2. Iconic macOS Control Center White Capsule Volume */}
          <section className="cc-tile flex flex-col gap-2 px-3 py-2.5">
            <div className="flex items-center justify-between">
              <span className="text-small font-semibold text-fg-2">Sound</span>
              <span className="text-small font-medium text-fg-2 tabular-nums">
                {audio.muted ? "Muted" : `${volume}%`}
              </span>
            </div>

            <div className="vol-capsule relative flex h-[26px] w-full items-center overflow-hidden rounded-full">
              <motion.div
                className="pointer-events-none absolute bottom-0 left-0 top-0 rounded-full"
                initial={false}
                animate={{ width: `${Math.max(volume > 0 ? 11 : 0, volume)}%` }}
                transition={{ type: "spring", stiffness: 420, damping: 36 }}
                style={{
                  background: "var(--c-vol-fill)",
                  boxShadow: volume > 0 ? "0 1px 4px rgba(0,0,0,0.16)" : "none",
                }}
              />
              <input
                type="range"
                min={0}
                max={100}
                aria-label="Volume"
                value={volume}
                onChange={(e) => dispatch({ action: "set_volume", value: Number(e.target.value) })}
                className="absolute inset-0 z-10 h-full w-full cursor-pointer opacity-0"
              />
              <button
                type="button"
                aria-label={audio.muted ? "Unmute" : "Mute"}
                onClick={() => dispatch({ action: "toggle_mute" })}
                className="relative z-20 ml-1 flex h-[20px] w-[20px] items-center justify-center rounded-full border-0 bg-transparent transition-opacity hover:opacity-80"
                style={{
                  color: volume >= 14 ? "var(--c-vol-icon-filled)" : "var(--c-vol-icon-empty)",
                }}
              >
                <VolumeIcon size={13} />
              </button>
            </div>

            {!audio.is_default_sink && audio.sink_name && (
              <Button
                variant="secondary"
                className="mt-0.5 h-7 w-full text-small"
                onClick={() => dispatch({ action: "set_default_sink" })}
              >
                Use {short} as Audio Output
              </Button>
            )}
          </section>

          {/* 3. Microphone Switcher + Always-Ready RMS Level Bar + Test 3s */}
          <section className="cc-tile flex flex-col gap-2 px-3 py-2.5">
            <div className="flex items-center justify-between gap-2">
              <span className="text-small font-semibold text-fg-2">Microphone</span>
              <div className="flex items-center gap-1.5">
                <Segmented
                  label="Microphone"
                  options={[
                    { value: "laptop", label: "Laptop" },
                    { value: "airpods", label: short },
                  ]}
                  value={micOnHeadphones ? "airpods" : "laptop"}
                  onChange={(target) => dispatch({ action: "set_mic_target", target })}
                />
                <motion.button
                  type="button"
                  whileTap={{ scale: 0.9 }}
                  aria-label={audio.mic_muted ? "Unmute microphone" : "Mute microphone"}
                  onClick={() => dispatch({ action: "toggle_mic_mute" })}
                  className={cx(
                    "flex h-6 w-6 items-center justify-center rounded-full border-0 transition-colors",
                    audio.mic_muted ? "bg-bad/20 text-bad" : "bg-fill text-fg hover:bg-fill-2"
                  )}
                >
                  {audio.mic_muted ? <MicOff size={12} /> : <Mic size={12} />}
                </motion.button>
              </div>
            </div>

            <div className="flex items-center gap-2">
              <div className="relative h-[7px] flex-1 overflow-hidden rounded-full bg-fill-2">
                <motion.div
                  className="h-full rounded-full"
                  initial={false}
                  animate={{
                    width: `${Math.round(micTest.level * 100)}%`,
                    backgroundColor: meterColor,
                  }}
                  transition={{ duration: 0.06, ease: "linear" }}
                />
              </div>
              <motion.button
                type="button"
                whileTap={{ scale: 0.94 }}
                disabled={testing}
                onClick={runMicTest}
                className={cx(
                  "rounded-full border-0 px-2.5 py-[3px] text-[10.5px] font-medium transition-colors",
                  micTest.phase === "recording"
                    ? "bg-bad/20 text-bad"
                    : micTest.phase === "playing"
                      ? "bg-ok/20 text-ok"
                      : "bg-fill text-fg hover:bg-fill-2"
                )}
              >
                {micTest.phase === "recording"
                  ? "Rec 3s…"
                  : micTest.phase === "playing"
                    ? "Playing…"
                    : "Test 3s"}
              </motion.button>
            </div>

            {micOnHeadphones && (
              <p className="m-0 text-[10px] text-fg-3">
                Call quality while in use. Stereo returns when switched to Laptop.
              </p>
            )}
          </section>
        </div>
      ) : (
        <div className="cc-tile flex flex-col items-center gap-2 px-3 py-3 text-center">
          <p className="m-0 text-small text-fg-2">
            {device
              ? `Open the case near this computer, or click Connect above.`
              : "Pair your headphones in your system's Bluetooth settings first."}
          </p>
        </div>
      )}

      {/* Footer */}
      <footer className="flex items-center justify-between pt-0.5">
        <span className="text-[10.5px] text-fg-3">PodStudio · {footerStatus}</span>
        <button
          type="button"
          onClick={onOpenSettings}
          className="flex items-center gap-0.5 rounded-control border-0 bg-transparent px-1.5 py-0.5 text-small font-medium text-fg-2 hover:bg-fill hover:text-fg"
        >
          Settings
          <ChevronRight size={13} aria-hidden />
        </button>
      </footer>

      <AnimatePresence>
        {notice && (
          <motion.p
            role="status"
            initial={{ opacity: 0, height: 0 }}
            animate={{ opacity: 1, height: "auto" }}
            exit={{ opacity: 0, height: 0 }}
            transition={ease}
            className="m-0 overflow-hidden rounded-control bg-fill px-2.5 py-1.5 text-center text-small text-fg-2"
          >
            {notice}
          </motion.p>
        )}
      </AnimatePresence>
    </div>
  );
}
