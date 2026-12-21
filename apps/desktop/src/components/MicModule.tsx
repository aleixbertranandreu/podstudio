import { motion } from "framer-motion";
import { Mic, MicOff } from "lucide-react";
import { AudioStatus, MicTestProgress } from "../types/podstudio";

interface MicModuleProps {
  connected: boolean;
  audio: AudioStatus;
  micTest: MicTestProgress;
  onTarget: (target: "laptop" | "airpods") => void;
  onToggleMute: () => void;
  onRunTest: () => void;
}

export function MicModule({
  connected,
  audio,
  micTest,
  onTarget,
  onToggleMute,
  onRunTest,
}: MicModuleProps) {
  const inHfp = audio.active_profile.toLowerCase().includes("headset");
  const activeTarget: "laptop" | "airpods" = connected && inHfp ? "airpods" : "laptop";
  const testing = micTest.phase === "recording" || micTest.phase === "playing";

  const meterColor =
    micTest.level > 0.82 ? "#FF453A" : micTest.level > 0.56 ? "#FFD60A" : "#30D158";

  return (
    <div className="cc-module flex flex-col gap-2 px-3 py-2.5">
      <div className="flex items-center justify-between gap-2">
        <span
          className="text-[11px] font-semibold tracking-[-0.01em]"
          style={{ color: "var(--text-secondary)" }}
        >
          Microphone
        </span>

        <div className="flex items-center gap-1.5">
          {/* Morphing Apple segmented control */}
          <div
            className="relative flex items-center rounded-[8px] p-[2px]"
            style={{ background: "var(--seg-track)" }}
          >
            {(["laptop", "airpods"] as const).map((t) => {
              const selected = activeTarget === t;
              return (
                <button
                  key={t}
                  type="button"
                  disabled={!connected && t === "airpods"}
                  onClick={() => onTarget(t)}
                  className="relative z-10 cursor-pointer rounded-[6px] border-0 bg-transparent px-2.5 py-[2px] text-[10.5px] font-medium capitalize transition-colors disabled:cursor-not-allowed disabled:opacity-40"
                  style={{
                    color: selected ? "var(--text-primary)" : "var(--text-secondary)",
                    fontWeight: selected ? 600 : 500,
                  }}
                >
                  {selected && (
                    <motion.span
                      layoutId="mic-target-pill"
                      transition={{ type: "spring", stiffness: 520, damping: 36 }}
                      className="absolute inset-0 -z-10 rounded-[6px]"
                      style={{
                        background: "var(--seg-thumb)",
                        boxShadow: "var(--seg-thumb-shadow)",
                      }}
                    />
                  )}
                  {t === "laptop" ? "Laptop" : "AirPods"}
                </button>
              );
            })}
          </div>

          <motion.button
            type="button"
            whileTap={{ scale: 0.9 }}
            onClick={onToggleMute}
            title="Mute / Unmute Microphone"
            className="flex h-[24px] w-[24px] cursor-pointer items-center justify-center rounded-full border-0 transition-colors"
            style={{
              background: audio.mic_muted ? "rgba(255, 69, 58, 0.22)" : "var(--pill-bg)",
              color: audio.mic_muted ? "var(--red)" : "var(--text-primary)",
            }}
          >
            {audio.mic_muted ? <MicOff size={12} /> : <Mic size={12} />}
          </motion.button>
        </div>
      </div>

      {/* Live RMS input bar + Test 3s */}
      <div className="flex items-center gap-2">
        <div
          className="relative h-[7px] flex-1 overflow-hidden rounded-full"
          style={{ background: "var(--vol-track)" }}
        >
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
          onClick={onRunTest}
          className="cursor-pointer rounded-full border-0 px-2.5 py-[3px] text-[10.5px] font-medium transition-colors disabled:cursor-default"
          style={{
            background:
              micTest.phase === "recording"
                ? "rgba(255, 69, 58, 0.24)"
                : micTest.phase === "playing"
                  ? "rgba(48, 209, 88, 0.22)"
                  : "var(--pill-bg)",
            color:
              micTest.phase === "recording"
                ? "#FF6961"
                : micTest.phase === "playing"
                  ? "#30D158"
                  : "var(--text-primary)",
          }}
        >
          {micTest.phase === "recording"
            ? "Rec 3s…"
            : micTest.phase === "playing"
              ? "Playing…"
              : "Test 3s"}
        </motion.button>
      </div>
    </div>
  );
}
