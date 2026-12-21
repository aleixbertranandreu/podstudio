import { AnimatePresence, motion } from "framer-motion";
import { ChevronDown, ChevronRight, X } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { BatteryStrip } from "./components/BatteryStrip";
import { HeroStage } from "./components/HeroStage";
import { MicModule } from "./components/MicModule";
import { NoiseControlModule } from "./components/NoiseControlModule";
import { SettingsView } from "./components/SettingsView";
import { VolumeCapsule } from "./components/VolumeCapsule";
import { IS_TAURI, usePodStudio } from "./hooks/usePodStudio";
import { OpenLidPopup } from "./OpenLidPopup";
import { codecLabel } from "./types/podstudio";

export function App() {
  const { snapshot, micTest, notice, dispatch, runMicTest, toggleOpenLidPreview } =
    usePodStudio();
  const [view, setView] = useState<"main" | "settings">(() => {
    const p = new URLSearchParams(window.location.search);
    return p.get("view") === "settings" ? "settings" : "main";
  });
  const [showSwitcher, setShowSwitcher] = useState(false);
  const [showPreviewLid, setShowPreviewLid] = useState(false);
  const [prefersLight, setPrefersLight] = useState(() =>
    window.matchMedia("(prefers-color-scheme: light)").matches
  );

  useEffect(() => {
    const mq = window.matchMedia("(prefers-color-scheme: light)");
    const listener = (e: MediaQueryListEvent) => setPrefersLight(e.matches);
    mq.addEventListener("change", listener);
    return () => mq.removeEventListener("change", listener);
  }, []);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        if (showPreviewLid) {
          setShowPreviewLid(false);
        } else if (view === "settings") {
          setView("main");
        } else if (IS_TAURI) {
          import("@tauri-apps/api/window").then(({ getCurrentWindow }) =>
            getCurrentWindow().hide()
          );
        }
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [view, showPreviewLid]);

  const isLight = useMemo(() => {
    if (snapshot.config.theme === "light") return true;
    if (snapshot.config.theme === "dark") return false;
    return prefersLight;
  }, [snapshot.config.theme, prefersLight]);

  const { device, aap, audio, devices, driver_status } = snapshot;
  const connected = Boolean(device?.connected);
  const canWriteAap = driver_status !== "windows_ble_only";

  return (
    <div
      className={`relative flex min-h-full w-full items-start justify-center p-1 ${
        isLight ? "theme-light" : "theme-dark"
      }`}
    >
      <motion.div
        layout
        transition={{ type: "spring", stiffness: 380, damping: 34 }}
        className="popover-shell relative w-[352px] overflow-hidden p-3.5"
      >
        <AnimatePresence mode="wait" initial={false}>
          {view === "main" ? (
            <motion.div
              key="main"
              initial={{ opacity: 0, x: -16 }}
              animate={{ opacity: 1, x: 0 }}
              exit={{ opacity: 0, x: -16 }}
              transition={{ type: "spring", stiffness: 420, damping: 34 }}
              className="flex flex-col gap-2.5"
            >
              {/* 1. Header */}
              <div className="relative flex items-center justify-between gap-2">
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-1">
                    <button
                      type="button"
                      onClick={() => devices.length > 1 && setShowSwitcher((v) => !v)}
                      className="flex min-w-0 cursor-pointer items-center gap-1 border-0 bg-transparent p-0 text-left"
                    >
                      <span className="truncate text-[13.5px] font-semibold tracking-[-0.015em]">
                        {device ? device.name : "No Headphones"}
                      </span>
                      {devices.length > 1 && (
                        <ChevronDown
                          size={13}
                          style={{ color: "var(--text-secondary)" }}
                        />
                      )}
                    </button>
                  </div>
                  <div
                    className="truncate text-[11px]"
                    style={{ color: "var(--text-secondary)" }}
                  >
                    {connected
                      ? `${device?.model_name || "Apple Audio"} · ${codecLabel(audio.active_profile)}`
                      : `${device?.model_name || "Paired device"} · Not Connected`}
                  </div>
                </div>

                <motion.button
                  type="button"
                  whileTap={{ scale: 0.94 }}
                  onClick={() =>
                    dispatch({
                      action: connected ? "disconnect" : "connect",
                      mac: device?.mac ?? null,
                    })
                  }
                  className="shrink-0 cursor-pointer rounded-full border-0 px-3 py-[4px] text-[11.5px] font-medium transition-colors"
                  style={{
                    background: connected ? "var(--pill-bg)" : "var(--accent)",
                    color: connected ? "var(--text-primary)" : "#FFFFFF",
                  }}
                >
                  {connected ? "Disconnect" : "Connect"}
                </motion.button>

                {/* Device Switcher Dropdown (AirPods Pro 3 / AirPods 4 / Max / Beats) */}
                <AnimatePresence>
                  {showSwitcher && (
                    <motion.div
                      initial={{ opacity: 0, y: -6, scale: 0.97 }}
                      animate={{ opacity: 1, y: 0, scale: 1 }}
                      exit={{ opacity: 0, y: -6, scale: 0.97 }}
                      transition={{ duration: 0.14 }}
                      className="popover-shell absolute left-0 top-[38px] z-40 w-[238px] p-1.5 shadow-2xl"
                    >
                      {devices.map((d) => {
                        const isCur = d.mac === device?.mac;
                        return (
                          <button
                            key={d.mac}
                            type="button"
                            onClick={() => {
                              setShowSwitcher(false);
                              dispatch({ action: "select_device", mac: d.mac });
                            }}
                            className="flex w-full cursor-pointer items-center justify-between rounded-xl border-0 px-2.5 py-1.5 text-left text-[11.5px] transition-colors"
                            style={{
                              background: isCur ? "var(--pill-bg)" : "transparent",
                              color: "var(--text-primary)",
                            }}
                          >
                            <div className="flex flex-col">
                              <span className="font-medium">{d.name}</span>
                              <span
                                className="text-[10px]"
                                style={{ color: "var(--text-secondary)" }}
                              >
                                {d.model_name}
                              </span>
                            </div>
                            {isCur && (
                              <span
                                className="h-2 w-2 rounded-full"
                                style={{ background: "var(--accent)" }}
                              />
                            )}
                          </button>
                        );
                      })}
                    </motion.div>
                  )}
                </AnimatePresence>
              </div>

              {/* 2. Studio Hardware Hero + Battery Strip */}
              <HeroStage device={device} aap={aap} isLight={isLight} />
              <BatteryStrip device={device} aap={aap} isLight={isLight} />

              {/* Transient Notice / Conversation Awareness Live Alert */}
              <AnimatePresence>
                {(notice || aap.speaking_detected) && (
                  <motion.div
                    initial={{ opacity: 0, height: 0 }}
                    animate={{ opacity: 1, height: "auto" }}
                    exit={{ opacity: 0, height: 0 }}
                    className="overflow-hidden rounded-xl px-2.5 py-1.5 text-[10.5px] font-medium"
                    style={{
                      background: "rgba(255, 214, 10, 0.14)",
                      color: isLight ? "#9A5B00" : "#FFD60A",
                    }}
                  >
                    {notice || "Conversation detected — lowering volume"}
                  </motion.div>
                )}
              </AnimatePresence>

              {/* 3. Capability-Aware Noise Control */}
              <NoiseControlModule
                device={device}
                aap={aap}
                canWriteAap={canWriteAap}
                onSelectMode={(mode) => dispatch({ action: "set_mode", mode })}
                onAdaptiveStrength={(value) =>
                  dispatch({ action: "set_adaptive_strength", value })
                }
              />

              {/* 4. Sound Capsule */}
              <VolumeCapsule
                connected={connected}
                audio={audio}
                onVolume={(value) => dispatch({ action: "set_volume", value })}
                onToggleMute={() => dispatch({ action: "toggle_mute" })}
                onSetDefaultSink={() => dispatch({ action: "set_default_sink" })}
              />

              {/* 5. Microphone Module + 3s Test */}
              <MicModule
                connected={connected}
                audio={audio}
                micTest={micTest}
                onTarget={(target) => dispatch({ action: "set_mic_target", target })}
                onToggleMute={() => dispatch({ action: "toggle_mic_mute" })}
                onRunTest={runMicTest}
              />

              {/* 6. Footer */}
              <div className="flex items-center justify-between pt-0.5">
                <span
                  className="text-[10.5px]"
                  style={{ color: "var(--text-secondary)" }}
                >
                  PodStudio v2 ·{" "}
                  {driver_status === "windows_ble_only"
                    ? "BLE Mode"
                    : aap.aap_connected
                      ? "AAP Live"
                      : "Standby"}
                </span>

                <button
                  type="button"
                  onClick={() => setView("settings")}
                  className="flex cursor-pointer items-center gap-0.5 rounded-lg border-0 bg-transparent px-1.5 py-0.5 text-[11.5px] font-medium transition-colors"
                  style={{ color: "var(--text-secondary)" }}
                >
                  Settings
                  <ChevronRight size={13} />
                </button>
              </div>
            </motion.div>
          ) : (
            <motion.div
              key="settings"
              initial={{ opacity: 0, x: 18 }}
              animate={{ opacity: 1, x: 0 }}
              exit={{ opacity: 0, x: 18 }}
              transition={{ type: "spring", stiffness: 420, damping: 34 }}
            >
              <SettingsView
                snapshot={snapshot}
                onBack={() => setView("main")}
                onDispatch={dispatch}
                onPreviewPopup={() => {
                  if (IS_TAURI) toggleOpenLidPreview();
                  else setShowPreviewLid(true);
                }}
              />
            </motion.div>
          )}
        </AnimatePresence>
      </motion.div>

      {/* Demo-mode inline iOS Open-Lid Pop-up Preview */}
      <AnimatePresence>
        {showPreviewLid && (
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            className="fixed inset-0 z-50 flex items-center justify-center bg-black/45 p-4 backdrop-blur-xs"
          >
            <div className="relative">
              <button
                type="button"
                onClick={() => setShowPreviewLid(false)}
                className="absolute right-3 top-3 z-20 flex h-6 w-6 cursor-pointer items-center justify-center rounded-full border-0"
                style={{ background: "var(--pill-bg)", color: "var(--text-primary)" }}
              >
                <X size={13} />
              </button>
              <OpenLidPopup
                embedded
                overrideTheme={isLight ? "light" : "dark"}
                onClose={() => setShowPreviewLid(false)}
              />
            </div>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}
