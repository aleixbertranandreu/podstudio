import { AnimatePresence, motion } from "framer-motion";
import {
  AAPState,
  BTDevice,
  MODE_ADAPTIVE,
  MODE_ANC,
  MODE_NAMES,
  MODE_OFF,
  MODE_TRANSPARENCY,
} from "../types/podstudio";

interface NoiseControlProps {
  device: BTDevice | null;
  aap: AAPState;
  canWriteAap: boolean;
  onSelectMode: (mode: number) => void;
  onAdaptiveStrength: (val: number) => void;
}

function ModeGlyph({ mode, active }: { mode: number; active: boolean }) {
  const stroke = active ? "#FFFFFF" : "currentColor";
  if (mode === MODE_OFF) {
    return (
      <svg width="20" height="20" viewBox="0 0 20 20" fill="none">
        <circle cx="10" cy="10" r="6.2" stroke={stroke} strokeWidth="1.65" />
        <circle cx="10" cy="10" r="1.9" fill={stroke} />
      </svg>
    );
  }
  if (mode === MODE_ANC) {
    return (
      <svg width="20" height="20" viewBox="0 0 20 20" fill="none">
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
      <svg width="20" height="20" viewBox="0 0 20 20" fill="none">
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
    <svg width="20" height="20" viewBox="0 0 20 20" fill="none">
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

export function NoiseControlModule({
  device,
  aap,
  canWriteAap,
  onSelectMode,
  onAdaptiveStrength,
}: NoiseControlProps) {
  const caps = device?.capabilities;
  // Capability-aware: hide module entirely for non-ANC devices (AirPods 1/2/3/4, Beats Solo 4)
  if (caps && !caps.has_anc) {
    return null;
  }

  const options = [
    { id: MODE_OFF, label: "Off" },
    { id: MODE_ANC, label: "ANC" },
    { id: MODE_TRANSPARENCY, label: "Transparency" },
    ...(caps?.has_adaptive ?? true ? [{ id: MODE_ADAPTIVE, label: "Adaptive" }] : []),
  ];

  const enabled = Boolean(device?.connected && aap.aap_connected && canWriteAap);
  const currentName =
    aap.listening_mode && MODE_NAMES[aap.listening_mode]
      ? MODE_NAMES[aap.listening_mode]
      : "—";

  return (
    <div className="cc-module flex flex-col gap-2.5 px-3 py-2.5">
      <div className="flex items-center justify-between">
        <span
          className="text-[11px] font-semibold tracking-[-0.01em]"
          style={{ color: "var(--text-secondary)" }}
        >
          Noise Control
        </span>
        <span className="text-[11px] font-medium" style={{ color: "var(--text-secondary)" }}>
          {currentName}
        </span>
      </div>

      <div
        className="grid gap-1"
        style={{ gridTemplateColumns: `repeat(${options.length}, minmax(0, 1fr))` }}
      >
        {options.map((opt) => {
          const active = enabled && aap.listening_mode === opt.id;
          return (
            <div key={opt.id} className="flex flex-col items-center gap-1.5">
              <motion.button
                type="button"
                disabled={!enabled}
                whileTap={enabled ? { scale: 0.91 } : undefined}
                whileHover={enabled ? { scale: 1.04 } : undefined}
                transition={{ type: "spring", stiffness: 460, damping: 26 }}
                onClick={() => onSelectMode(opt.id)}
                className="relative flex h-[44px] w-[44px] cursor-pointer items-center justify-center rounded-full border-0 transition-colors disabled:cursor-not-allowed disabled:opacity-40"
                style={{
                  background: active ? "var(--accent)" : "var(--pill-bg)",
                  color: active ? "#FFFFFF" : "var(--text-primary)",
                  boxShadow: active ? "0 4px 14px rgba(10, 132, 255, 0.38)" : "none",
                }}
              >
                <ModeGlyph mode={opt.id} active={active} />
              </motion.button>
              <span
                className="text-[10px] font-medium transition-colors"
                style={{
                  color: !enabled
                    ? "var(--text-tertiary)"
                    : active
                      ? "var(--text-primary)"
                      : "var(--text-secondary)",
                  fontWeight: active ? 600 : 500,
                }}
              >
                {opt.label}
              </span>
            </div>
          );
        })}
      </div>

      {/* Smooth spring height expansion for Adaptive Strength */}
      <AnimatePresence initial={false}>
        {enabled && aap.listening_mode === MODE_ADAPTIVE && (
          <motion.div
            key="adaptive-slider"
            initial={{ height: 0, opacity: 0 }}
            animate={{ height: "auto", opacity: 1 }}
            exit={{ height: 0, opacity: 0 }}
            transition={{ type: "spring", stiffness: 360, damping: 32 }}
            className="overflow-hidden"
          >
            <div className="flex flex-col gap-1.5 pt-1">
              <div className="flex items-center justify-between text-[10.5px]">
                <span style={{ color: "var(--text-secondary)" }}>Adaptive Level</span>
                <span style={{ color: "var(--text-secondary)" }}>{aap.auto_anc_strength}%</span>
              </div>
              <input
                type="range"
                min={0}
                max={100}
                value={aap.auto_anc_strength}
                onChange={(e) => onAdaptiveStrength(Number(e.target.value))}
                className="apple-thin"
                style={{
                  background: `linear-gradient(90deg, var(--accent) ${aap.auto_anc_strength}%, var(--vol-track) ${aap.auto_anc_strength}%)`,
                }}
              />
            </div>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}
