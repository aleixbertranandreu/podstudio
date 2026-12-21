import { motion } from "framer-motion";
import { Zap } from "lucide-react";
import { AAPState, BTDevice, BatteryInfo } from "../types/podstudio";

interface BatteryStripProps {
  device: BTDevice | null;
  aap: AAPState;
  isLight: boolean;
}

function BatteryPill({
  label,
  info,
  connected,
  isLight,
}: {
  label: string;
  info: BatteryInfo;
  connected: boolean;
  isLight: boolean;
}) {
  const hasVal = connected && info.level !== null;
  const pct = hasVal ? Math.max(0, Math.min(100, info.level!)) : 0;
  const cached = Boolean(info.cached && !info.available);

  let fillColor = isLight ? "rgba(29, 29, 31, 0.85)" : "rgba(255, 255, 255, 0.94)";
  if (info.charging && !cached) fillColor = "#30D158";
  else if (hasVal && pct <= 15) fillColor = "#FF453A";
  else if (hasVal && pct <= 30) fillColor = "#FF9F0A";

  return (
    <div className="flex items-center justify-center gap-1.5">
      <span
        className="text-[10.5px] font-medium"
        style={{ color: "var(--text-secondary)" }}
      >
        {label}
      </span>

      {/* Apple horizontal battery capsule */}
      <div className="relative flex items-center">
        <div
          className="relative h-[12px] w-[23px] overflow-hidden rounded-[3.5px] p-[1.5px]"
          style={{
            border: `1px solid ${
              isLight
                ? cached
                  ? "rgba(29,29,31,0.24)"
                  : "rgba(29,29,31,0.42)"
                : cached
                  ? "rgba(255,255,255,0.26)"
                  : "rgba(255,255,255,0.46)"
            }`,
          }}
        >
          {hasVal && (
            <motion.div
              className="h-full rounded-[1.5px]"
              initial={false}
              animate={{
                width: `${Math.max(8, pct)}%`,
                backgroundColor: fillColor,
                opacity: cached ? 0.42 : 0.96,
              }}
              transition={{ type: "spring", stiffness: 260, damping: 28 }}
            />
          )}
          {hasVal && info.charging && !cached && (
            <Zap
              size={8}
              className="absolute left-1/2 top-1/2 -translate-x-1/2 -translate-y-1/2 fill-current"
              style={{ color: isLight ? "#FFFFFF" : "#111113" }}
            />
          )}
        </div>
        <div
          className="ml-[1px] h-[4.5px] w-[1.8px] rounded-r-full"
          style={{
            background: isLight ? "rgba(29,29,31,0.38)" : "rgba(255,255,255,0.42)",
          }}
        />
      </div>

      <span
        className="text-[11px] font-semibold"
        style={{
          color: !hasVal
            ? "var(--text-tertiary)"
            : cached
              ? "var(--text-secondary)"
              : "var(--text-primary)",
        }}
      >
        {hasVal ? `${cached ? "~" : ""}${pct}%` : "—"}
      </span>
    </div>
  );
}

export function BatteryStrip({ device, aap, isLight }: BatteryStripProps) {
  const connected = Boolean(device?.connected);
  const single = Boolean(device?.capabilities.single_battery);

  if (single) {
    return (
      <div className="flex w-full items-center justify-center py-0.5">
        <BatteryPill
          label="Battery"
          info={aap.left}
          connected={connected}
          isLight={isLight}
        />
      </div>
    );
  }

  return (
    <div className="grid w-full grid-cols-3 items-center gap-1 py-0.5">
      <BatteryPill label="L" info={aap.left} connected={connected} isLight={isLight} />
      <BatteryPill label="Case" info={aap.case} connected={connected} isLight={isLight} />
      <BatteryPill label="R" info={aap.right} connected={connected} isLight={isLight} />
    </div>
  );
}
