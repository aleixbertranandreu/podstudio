import { motion } from "framer-motion";
import { Zap } from "lucide-react";
import {
  BatteryInfo,
  MODE_ADAPTIVE,
  MODE_ANC,
  MODE_TRANSPARENCY,
} from "../types/podstudio";
import { ArtFamily, DeviceArt, Part, isSingle } from "./DeviceArt";
import { cx } from "./ui";

export interface HeroPiece {
  part: Part;
  label: string;
  info: BatteryInfo;
}

function BatteryCapsule({ info, live }: { info: BatteryInfo; live: boolean }) {
  const known = info.level !== null && (live || info.cached);
  const pct = known ? Math.max(0, Math.min(100, info.level!)) : 0;
  const stale = !live || (info.cached && !info.available);

  let fill = "var(--c-fg)";
  if (info.charging && !stale) fill = "var(--c-ok)";
  else if (known && pct <= 15) fill = "var(--c-bad)";
  else if (known && pct <= 30) fill = "#FF9F0A";

  return (
    <div className="flex items-center justify-center gap-1.5">
      <div className="relative flex items-center">
        <div
          className="relative h-[11px] w-[22px] overflow-hidden rounded-[3.2px] p-[1.4px]"
          style={{
            border: `1px solid ${stale ? "var(--c-fg-3)" : "var(--c-fg-2)"}`,
          }}
        >
          {known && (
            <motion.div
              className="h-full rounded-[1.4px]"
              initial={false}
              animate={{
                width: `${Math.max(10, pct)}%`,
                backgroundColor: fill,
                opacity: stale ? 0.42 : 0.95,
              }}
              transition={{ type: "spring", stiffness: 280, damping: 28 }}
            />
          )}
          {known && info.charging && !stale && (
            <Zap
              size={8}
              className="absolute left-1/2 top-1/2 -translate-x-1/2 -translate-y-1/2 fill-current"
              style={{ color: "var(--c-surface)" }}
            />
          )}
        </div>
        <div
          className="ml-[1px] h-[4px] w-[1.6px] rounded-r-full"
          style={{ background: stale ? "var(--c-fg-3)" : "var(--c-fg-2)" }}
        />
      </div>

      <span
        className={cx(
          "text-small font-semibold tabular-nums",
          !known
            ? "text-fg-3"
            : stale
              ? "text-fg-2"
              : pct <= 15 && !info.charging
                ? "text-bad"
                : "text-fg"
        )}
      >
        {known ? `${stale ? "~" : ""}${pct}%` : "—"}
      </span>
    </div>
  );
}

const AURA_COLORS: Record<number, string> = {
  [MODE_ANC]: "rgba(10, 132, 255, 0.24)",
  [MODE_TRANSPARENCY]: "rgba(48, 209, 88, 0.22)",
  [MODE_ADAPTIVE]: "rgba(94, 92, 230, 0.26)",
};

/** Studio hardware hero with ambient listening-mode aura & crisp Apple battery capsules. */
export function Hero({
  family,
  live,
  mode,
  pieces,
}: {
  family: ArtFamily;
  live: boolean;
  mode?: number | null;
  pieces: HeroPiece[];
}) {
  const single = isSingle(family);
  const shown = single ? pieces.slice(0, 1) : pieces;
  const aura = (live && mode && AURA_COLORS[mode]) || "rgba(142, 142, 147, 0.12)";

  return (
    <div className="relative flex flex-col items-center">
      {/* Subtle Apple Control Center ambient mode aura */}
      <motion.div
        aria-hidden
        className="pointer-events-none absolute top-1 h-[66px] w-[220px] rounded-full blur-2xl"
        animate={{ backgroundColor: aura, opacity: live ? 0.68 : 0.18 }}
        transition={{ duration: 0.45, ease: "easeOut" }}
      />

      <div className={cx("relative grid w-full items-end gap-1", single ? "grid-cols-1" : "grid-cols-3")}>
        {shown.map((p, idx) => {
          const present = live && (p.info.available || p.info.level !== null);
          const isBud = p.part === "left" || p.part === "right" || single;
          return (
            <figure key={p.part} className="m-0 flex flex-col items-center gap-2">
              <motion.div
                className={cx(
                  "flex items-center justify-center",
                  single ? "h-[88px]" : "h-[74px]"
                )}
                animate={{
                  y: live && isBud ? (idx === 0 ? [-1.2, 1.4, -1.2] : [1.4, -1.2, 1.4]) : 0,
                  opacity: present ? 1 : p.part === "case" ? 0.56 : 0.46,
                }}
                transition={{
                  y: { duration: 4.0, repeat: Infinity, ease: "easeInOut" },
                  opacity: { duration: 0.28 },
                }}
              >
                <DeviceArt
                  family={family}
                  part={single ? "single" : p.part}
                  led={live && p.part === "case" && p.info.charging}
                />
              </motion.div>

              <figcaption className="flex flex-col items-center gap-0.5">
                <BatteryCapsule info={p.info} live={live} />
                {!single && (
                  <span className="text-[10px] font-medium text-fg-3">{p.label}</span>
                )}
              </figcaption>
            </figure>
          );
        })}
      </div>
    </div>
  );
}
