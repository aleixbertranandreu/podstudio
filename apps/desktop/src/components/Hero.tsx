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

const MODE_TINT: Record<number, string> = {
  [MODE_ANC]: "var(--c-mode-anc)",
  [MODE_TRANSPARENCY]: "var(--c-mode-trans)",
  [MODE_ADAPTIVE]: "var(--c-mode-adaptive)",
};

/** Hardware silhouette and per-part battery readout. */
export function Hero({
  family,
  live,
  mode,
  pieces,
  className,
}: {
  family: ArtFamily;
  live: boolean;
  mode?: number | null;
  pieces: HeroPiece[];
  className?: string;
}) {
  const single = isSingle(family);
  const shown = single ? pieces.slice(0, 1) : pieces;
  const tint = live && mode ? MODE_TINT[mode] : undefined;

  return (
    <div
      className={cx(
        "grid w-full items-end gap-1",
        single ? "grid-cols-1" : "grid-cols-3",
        className
      )}
      style={
        tint
          ? { backgroundImage: `radial-gradient(65% 85% at 50% 42%, ${tint}, transparent)` }
          : undefined
      }
    >
      {shown.map((p) => {
        const present = live && (p.info.available || p.info.level !== null);
        return (
          <figure key={p.part} className="m-0 flex flex-col items-center gap-2">
            <div
              className={cx(
                "flex items-end justify-center transition-opacity duration-200",
                single ? "h-[88px]" : "h-[70px]",
                present ? "opacity-100" : "opacity-45"
              )}
            >
              <DeviceArt
                family={family}
                part={single ? "single" : p.part}
                led={live && p.part === "case" && p.info.charging}
              />
            </div>
            <figcaption className="flex flex-col items-center gap-0.5">
              <BatteryCapsule info={p.info} live={live} />
              {!single && <span className="text-small text-fg-3">{p.label}</span>}
            </figcaption>
          </figure>
        );
      })}
    </div>
  );
}
