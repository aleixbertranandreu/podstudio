import { Zap } from "lucide-react";
import { BatteryInfo } from "../types/podstudio";
import { ArtFamily, DeviceArt, Part, isSingle } from "./DeviceArt";
import { cx } from "./ui";

export interface HeroPiece {
  part: Part;
  label: string;
  info: BatteryInfo;
}

function Level({ info, live }: { info: BatteryInfo; live: boolean }) {
  const known = info.level !== null && (live || info.cached);
  if (!known) return <span className="text-body font-medium text-fg-3">—</span>;
  const pct = Math.max(0, Math.min(100, info.level!));
  const stale = !live || (info.cached && !info.available);
  return (
    <span
      className={cx(
        "inline-flex items-center gap-0.5 text-body font-medium tabular-nums",
        stale ? "text-fg-2" : pct <= 15 && !info.charging ? "text-bad" : "text-fg"
      )}
    >
      {info.charging && !stale && <Zap size={11} className="fill-current text-ok" aria-label="Charging" />}
      {pct}%
    </span>
  );
}

/** Device illustration with each battery directly under the piece it belongs to. */
export function Hero({
  family,
  live,
  pieces,
}: {
  family: ArtFamily;
  live: boolean;
  pieces: HeroPiece[];
}) {
  const single = isSingle(family);
  const shown = single ? pieces.slice(0, 1) : pieces;
  return (
    <div className={cx("grid items-end", single ? "grid-cols-1" : "grid-cols-3")}>
      {shown.map((p) => {
        const present = live && (p.info.available || p.info.level !== null);
        return (
          <figure key={p.part} className="m-0 flex flex-col items-center gap-2.5">
            <div
              className={cx(
                "flex items-end justify-center transition-opacity duration-300",
                single ? "h-[86px]" : "h-16",
                present ? "opacity-100" : "opacity-45"
              )}
            >
              <DeviceArt
                family={family}
                part={single ? "single" : p.part}
                led={live && p.part === "case" && p.info.charging}
              />
            </div>
            <figcaption className="flex flex-col items-center">
              <Level info={p.info} live={live} />
              {!single && <span className="text-small text-fg-3">{p.label}</span>}
            </figcaption>
          </figure>
        );
      })}
    </div>
  );
}
