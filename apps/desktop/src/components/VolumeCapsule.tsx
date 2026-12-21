import { motion } from "framer-motion";
import { Volume2, VolumeX } from "lucide-react";
import { AudioStatus } from "../types/podstudio";

interface VolumeCapsuleProps {
  connected: boolean;
  audio: AudioStatus;
  onVolume: (pct: number) => void;
  onToggleMute: () => void;
  onSetDefaultSink: () => void;
}

export function VolumeCapsule({
  connected,
  audio,
  onVolume,
  onToggleMute,
  onSetDefaultSink,
}: VolumeCapsuleProps) {
  const pct = connected ? (audio.muted ? 0 : audio.volume_pct) : 0;

  return (
    <div className="cc-module flex flex-col gap-2 px-3 py-2.5">
      <div className="flex items-center justify-between">
        <span
          className="text-[11px] font-semibold tracking-[-0.01em]"
          style={{ color: "var(--text-secondary)" }}
        >
          Sound
        </span>
        <span className="text-[11px] font-medium" style={{ color: "var(--text-secondary)" }}>
          {!connected ? "—" : audio.muted ? "Muted" : `${audio.volume_pct}%`}
        </span>
      </div>

      {/* Iconic macOS thick white capsule slider */}
      <div
        className="relative flex h-[26px] w-full items-center overflow-hidden rounded-full"
        style={{
          background: "var(--vol-track)",
          border: "1px solid var(--module-border)",
        }}
      >
        <motion.div
          className="pointer-events-none absolute bottom-0 left-0 top-0 rounded-full"
          initial={false}
          animate={{ width: `${Math.max(pct > 0 ? 11 : 0, pct)}%` }}
          transition={{ type: "spring", stiffness: 420, damping: 36 }}
          style={{
            background: "var(--vol-fill)",
            boxShadow: pct > 0 ? "0 1px 4px rgba(0,0,0,0.16)" : "none",
          }}
        />

        <input
          type="range"
          min={0}
          max={100}
          disabled={!connected}
          value={pct}
          onChange={(e) => onVolume(Number(e.target.value))}
          aria-label="Volume"
          className="absolute inset-0 z-10 h-full w-full cursor-pointer opacity-0 disabled:cursor-not-allowed"
        />

        <button
          type="button"
          disabled={!connected}
          onClick={onToggleMute}
          title="Mute / Unmute"
          className="relative z-20 ml-1 flex h-[20px] w-[20px] cursor-pointer items-center justify-center rounded-full border-0 bg-transparent transition-opacity hover:opacity-80 disabled:cursor-not-allowed"
          style={{
            color: pct >= 14 ? "var(--vol-icon-filled)" : "var(--vol-icon-empty)",
          }}
        >
          {audio.muted || pct === 0 ? <VolumeX size={13} /> : <Volume2 size={13} />}
        </button>
      </div>

      {connected && !audio.is_default_sink && audio.sink_name && (
        <button
          type="button"
          onClick={onSetDefaultSink}
          className="mt-0.5 w-full cursor-pointer rounded-full border-0 py-1 text-[11px] font-medium transition-colors"
          style={{ background: "var(--pill-bg)", color: "var(--text-primary)" }}
        >
          Use as Audio Output
        </button>
      )}
    </div>
  );
}
