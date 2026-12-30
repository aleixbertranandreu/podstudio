import { Heart } from "lucide-react";
import { useState } from "react";
import { ago, t } from "../lib/i18n";
import { HeartRate } from "../types/podstudio";
import { Button, cx } from "./ui";

/** Seconds each point of the history covers. */
const SPAN = 10;
const HEIGHT = 44;
/** Points across, at least: the line starts at the right and grows, instead of stretching. */
const ACROSS = 30;

/** The line of the last half hour. Breaks where nothing was measured. */
function History({
  points,
  low,
  high,
  average,
}: {
  points: (number | null)[];
  low: number;
  high: number;
  average: number | null;
}) {
  const [hover, setHover] = useState<number | null>(null);
  // A steady pulse should look steady: never zoom in on less than 30 beats.
  const middle = (low + high) / 2;
  const half = Math.max(15, (high - low) / 2 + 3);
  const last = points.length - 1;
  const across = Math.max(ACROSS, last);
  const x = (i: number) => 100 - ((last - i) / across) * 100;
  const y = (bpm: number) => HEIGHT / 2 - ((bpm - middle) / half) * (HEIGHT / 2 - 5);

  let path = "";
  points.forEach((bpm, i) => {
    if (bpm === null) return;
    const starts = i === 0 || points[i - 1] === null;
    // A point on its own still shows, as a dot.
    path += `${starts ? "M" : "L"}${x(i)} ${y(bpm)}${starts ? "h0.01" : ""}`;
  });

  const at = hover !== null && points[hover] != null ? hover : null;
  const when = at !== null ? ago(Date.now() / 1000 - (last - at) * SPAN) : null;
  const mark = at ?? (points[last] != null ? last : null);
  return (
    <div
      className="relative mx-1"
      style={{ height: HEIGHT }}
      onPointerMove={(e) => {
        const box = e.currentTarget.getBoundingClientRect();
        const i = last - Math.round((1 - (e.clientX - box.left) / box.width) * across);
        setHover(i >= 0 ? Math.min(last, i) : null);
      }}
      onPointerLeave={() => setHover(null)}
    >
      {average !== null && (
        <span className="absolute inset-x-0 h-px bg-edge" style={{ top: y(average) }} aria-hidden />
      )}
      <svg
        viewBox={`0 0 100 ${HEIGHT}`}
        preserveAspectRatio="none"
        className="relative h-full w-full overflow-visible"
        role="img"
        aria-label={t.heartRange(low, high)}
      >
        <path
          d={path}
          fill="none"
          stroke="var(--c-heart)"
          strokeWidth={2}
          strokeLinecap="round"
          strokeLinejoin="round"
          vectorEffect="non-scaling-stroke"
        />
      </svg>
      {at !== null && (
        <span
          className="pointer-events-none absolute inset-y-0 w-px bg-edge"
          style={{ left: `${x(at)}%` }}
          aria-hidden
        />
      )}
      {mark !== null && (
        <span
          className="pointer-events-none absolute h-2 w-2 -translate-x-1/2 -translate-y-1/2 rounded-full"
          style={{ left: `${x(mark)}%`, top: y(points[mark]!), background: "var(--c-heart)" }}
          aria-hidden
        />
      )}
      {at !== null && (
        <span
          className="pointer-events-none absolute -top-5 whitespace-nowrap rounded-control border border-edge px-1.5 py-0.5 text-small text-fg tabular-nums"
          style={{
            background: "var(--c-menu)",
            left: `${x(at)}%`,
            transform: `translateX(-${x(at)}%)`,
          }}
        >
          {points[at]}
          {when && <span className="text-fg-2"> · {when}</span>}
        </span>
      )}
    </div>
  );
}

export function HeartCard({ heart, onChange }: { heart: HeartRate; onChange: (on: boolean) => void }) {
  const on = heart.status !== "off";
  const live = heart.status === "live" && heart.bpm !== null;
  const sensing = live || heart.status === "measuring";
  const line = heart.low !== null && heart.high !== null;
  const status = {
    off: t.heartHint,
    measuring: t.heartMeasuring,
    live: "",
    not_worn: t.heartNotWorn,
    no_reading: t.heartNoReading,
    in_use: t.heartInUse,
    unavailable: t.heartUnavailable,
  }[heart.status];

  return (
    <div className="card flex flex-col gap-1.5 py-2 pl-2 pr-3">
      <div className="flex min-h-8 items-center gap-2">
        <span className="grid h-8 w-8 shrink-0 place-items-center">
          <Heart
            size={16}
            aria-hidden
            className={cx(
              sensing ? "fill-current" : "text-fg-2",
              live && "heart-beat",
              heart.status === "measuring" && "heart-seek"
            )}
            style={{
              ...(sensing && { color: "var(--c-heart)" }),
              ...(live && { animationDuration: `${(60 / heart.bpm!).toFixed(2)}s` }),
            }}
          />
        </span>
        <div className="min-w-0 flex-1" role="status">
          {live ? (
            <p className="m-0 flex items-baseline gap-1">
              <span className="text-[22px] font-semibold leading-7 tracking-tight text-fg tabular-nums">
                {heart.bpm}
              </span>
              <span className="text-small text-fg-2">{t.bpm}</span>
            </p>
          ) : (
            <>
              <p className="m-0 text-body text-fg">{t.heartRate}</p>
              <p className="m-0 text-small text-fg-2">{status}</p>
            </>
          )}
        </div>
        <Button size="sm" onClick={() => onChange(!on)}>
          {on ? t.heartStop : t.heartStart}
        </Button>
      </div>
      {line && (
        <>
          <History points={heart.history} low={heart.low!} high={heart.high!} average={heart.average} />
          <div className="flex justify-between px-1 pb-0.5 text-small text-fg-2 tabular-nums">
            <span>{heart.low !== heart.high && t.heartRange(heart.low!, heart.high!)}</span>
            {heart.average !== null && <span>{t.heartAverage(heart.average)}</span>}
          </div>
        </>
      )}
    </div>
  );
}
