import { Variants, motion } from "framer-motion";
import { Zap } from "lucide-react";
import { useEffect, useState } from "react";
import { ago } from "../lib/i18n";
import { BatteryInfo } from "../types/podstudio";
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
  else if (known && pct <= 30) fill = "var(--c-warn)";

  return (
    <div className="flex items-center justify-center gap-1.5">
      <div className="relative flex items-center" aria-hidden>
        <div
          className="relative h-[11px] w-[22px] overflow-hidden rounded-[3px] p-[1.5px]"
          style={{ border: `1px solid ${stale ? "var(--c-fg-3)" : "var(--c-fg-2)"}` }}
        >
          {known && (
            <div
              className="h-full rounded-[1.5px] transition-[width,background-color,opacity] duration-200"
              style={{
                width: `${Math.max(10, pct)}%`,
                backgroundColor: fill,
                opacity: stale ? 0.42 : 0.95,
              }}
            />
          )}
          {known && info.charging && !stale && (
            <Zap
              size={8}
              className="absolute left-1/2 top-1/2 -translate-x-1/2 -translate-y-1/2 fill-current text-surface"
            />
          )}
        </div>
        <div
          className="ml-[1px] h-[4px] w-[1.5px] rounded-r-full"
          style={{ backgroundColor: stale ? "var(--c-fg-3)" : "var(--c-fg-2)" }}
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
                : pct <= 30 && !info.charging
                  ? "text-warn"
                  : "text-fg"
        )}
      >
        {known ? `${stale ? "~" : ""}${pct}%` : "—"}
      </span>
    </div>
  );
}

/** The case comes up first, then the buds come out from behind it to each side. */
const from = (x: number, delay: number): Variants => ({
  hidden: { opacity: 0, x, y: 22, rotate: x / 5, scale: 0.72 },
  shown: {
    opacity: 1,
    x: 0,
    y: 0,
    rotate: 0,
    scale: 1,
    transition: {
      type: "spring",
      stiffness: 210,
      damping: 19,
      delay,
      opacity: { duration: 0.16, delay },
    },
  },
});
const ART: Record<Part, Variants> = {
  left: from(78, 0.2),
  right: from(-78, 0.2),
  case: from(0, 0.06),
  single: from(0, 0.06),
};
const READING: Variants = {
  hidden: { opacity: 0, y: 6 },
  shown: { opacity: 1, y: 0, transition: { duration: 0.28, delay: 0.42, ease: [0.2, 0, 0, 1] } },
};

/** How long ago an old level was read. Keeps itself up to date. */
function Age({ info, live }: { info: BatteryInfo; live: boolean }) {
  const [, tick] = useState(0);
  const old = info.level !== null && (!live || !info.available) ? info.seen_ts : undefined;
  useEffect(() => {
    if (!old) return;
    const timer = window.setInterval(() => tick((n) => n + 1), 60_000);
    return () => window.clearInterval(timer);
  }, [old]);
  const text = ago(old);
  return text && <span className="whitespace-nowrap text-small text-fg-3">{text}</span>;
}

/** Hardware picture and per-part battery readout. */
export function Hero({
  family,
  live,
  pieces,
  className,
  scale = 1,
}: {
  family: ArtFamily;
  live: boolean;
  pieces: HeroPiece[];
  className?: string;
  /** Picture size. The entrance plays inside a parent that goes "hidden" to "shown". */
  scale?: number;
}) {
  const single = isSingle(family);
  const shown = single ? pieces.slice(0, 1) : pieces;

  return (
    <div
      className={cx(
        "grid w-full items-start gap-1",
        single ? "grid-cols-1" : "grid-cols-3",
        className
      )}
    >
      {shown.map((p) => {
        const present = live && (p.info.available || p.info.level !== null);
        return (
          <figure key={p.part} className="m-0 flex flex-col items-center gap-2">
            <motion.div
              variants={ART[single ? "single" : p.part]}
              className={cx("relative", p.part === "case" && "z-10")}
            >
              <div
                className={cx(
                  "flex items-end justify-center transition-opacity duration-200",
                  present ? "opacity-100" : "opacity-45"
                )}
                style={{ height: (single ? 92 : 74) * scale }}
              >
                <DeviceArt
                  family={family}
                  part={single ? "single" : p.part}
                  led={live && p.part === "case" && p.info.charging}
                  scale={scale}
                />
              </div>
            </motion.div>
            <motion.figcaption variants={READING} className="flex flex-col items-center gap-0.5">
              <BatteryCapsule info={p.info} live={live} />
              {!single && <span className="text-small text-fg-3">{p.label}</span>}
              <Age info={p.info} live={live} />
            </motion.figcaption>
          </figure>
        );
      })}
    </div>
  );
}
