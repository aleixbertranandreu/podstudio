/**
 * PodStudio's own line-art device illustrations.
 *
 * Drawn 1:1 in display pixels so the 1.5px stroke stays crisp; shapes are
 * layered back-to-front with an opaque fill so overlaps occlude cleanly.
 * Colours come from theme tokens (--c-illo*), so every model renders at the
 * same quality in light and dark, with no third-party imagery or logos.
 */
import { ReactNode } from "react";

export type Part = "left" | "right" | "case" | "single";

const base = {
  fill: "var(--c-illo)",
  stroke: "var(--c-illo-line)",
  strokeWidth: 1.5,
  strokeLinejoin: "round" as const,
  strokeLinecap: "round" as const,
};
const detail = { fill: "none", stroke: "var(--c-illo-detail)", strokeWidth: 1.5, strokeLinecap: "round" as const };
const dot = { fill: "var(--c-illo-detail)", stroke: "none" };

function Svg({ w, h, mirror, label, children }: { w: number; h: number; mirror?: boolean; label: string; children: ReactNode }) {
  return (
    <svg width={w} height={h} viewBox={`0 0 ${w} ${h}`} role="img" aria-label={label} className="block overflow-visible">
      <g {...base} transform={mirror ? `translate(${w} 0) scale(-1 1)` : undefined}>
        {children}
      </g>
    </svg>
  );
}

/* ── Buds ─────────────────────────────────────────────── */

function ProBud({ mirror }: { mirror?: boolean }) {
  return (
    <Svg w={40} h={64} mirror={mirror} label={mirror ? "Right earbud" : "Left earbud"}>
      <path d="M10 25 L11 57.5 C11.1 60.3 12.8 61.8 14.75 61.8 C16.7 61.8 18.4 60.3 18.5 57.5 L19.5 27 Z" />
      <path d="M13 58.6 H16.5" {...detail} />
      <path d="M6.5 17 C6.5 8.8 12.8 3.4 20.6 3.4 C28 3.4 32.6 8.4 32.6 15.4 C32.6 23 26.6 29.4 18.8 29.4 C11.4 29.4 6.5 24.6 6.5 17 Z" />
      <ellipse cx="30" cy="14.5" rx="6.2" ry="7.8" transform="rotate(-14 30 14.5)" />
      <ellipse cx="30.6" cy="14.4" rx="2.3" ry="3.4" transform="rotate(-14 30.6 14.4)" {...dot} />
      <path d="M12.5 11.5 L15.5 9.6" {...detail} />
    </Svg>
  );
}

function OpenBud({ mirror }: { mirror?: boolean }) {
  return (
    <Svg w={40} h={64} mirror={mirror} label={mirror ? "Right earbud" : "Left earbud"}>
      <path d="M11 25 L11.6 58 C11.7 60.6 13.3 62 15.1 62 C16.9 62 18.5 60.6 18.6 58 L19.4 27 Z" />
      <path d="M13.4 59 H16.8" {...detail} />
      <path d="M6.2 16.4 C6.2 8.4 12.6 3 20.6 3 C28.6 3 34 8.4 34 15.8 C34 23.8 28 29.6 20 29.6 C12 29.6 6.2 24.6 6.2 16.4 Z" />
      <ellipse cx="27.4" cy="14.6" rx="3.4" ry="4.8" transform="rotate(-12 27.4 14.6)" {...dot} />
    </Svg>
  );
}

function BeatsBud({ mirror }: { mirror?: boolean }) {
  return (
    <Svg w={44} h={46} mirror={mirror} label={mirror ? "Right earbud" : "Left earbud"}>
      <path d="M12.5 13 C11 6.4 16.6 2.2 22.8 3.4 C26 4 27.2 6.8 25.6 9.4 Z" />
      <path d="M4.8 25.4 C4.8 15.4 11.4 8.8 20.8 8.8 C30 8.8 36 14.8 36 23.4 C36 33 29.4 40 20.4 40 C11.4 40 4.8 34 4.8 25.4 Z" />
      <ellipse cx="34" cy="22.4" rx="5.8" ry="7.2" transform="rotate(-10 34 22.4)" />
      <ellipse cx="34.6" cy="22.3" rx="2.1" ry="3.1" transform="rotate(-10 34.6 22.3)" {...dot} />
      <path d="M11.5 28.5 C14 32.4 19.6 33.4 24 31" {...detail} />
    </Svg>
  );
}

/* ── Cases ────────────────────────────────────────────── */

function Case({ w, h, r, seam, led }: { w: number; h: number; r: number; seam: number; led?: boolean }) {
  return (
    <Svg w={w} h={h} label="Charging case">
      <rect x="0.75" y="0.75" width={w - 1.5} height={h - 1.5} rx={r} />
      <path d={`M1.2 ${seam} H${w - 1.2}`} {...detail} />
      <path d={`M${w / 2 - 5} ${seam - 2.8} H${w / 2 + 5}`} {...detail} />
      <circle cx={w / 2} cy={seam + (h - seam) * 0.45} r="1.6" fill={led ? "var(--c-ok)" : "var(--c-illo-detail)"} stroke="none" />
    </Svg>
  );
}

/* ── Over-ear ─────────────────────────────────────────── */

function Max() {
  return (
    <Svg w={86} h={86} label="Headphones">
      <path d="M18 47 V30 C18 15 29 5.5 43 5.5 C57 5.5 68 15 68 30 V47" fill="none" />
      <path d="M21 27 C22.4 15.4 31.4 9.4 43 9.4 C54.6 9.4 63.6 15.4 65 27 C60.6 20.4 53 16.8 43 16.8 C33 16.8 25.4 20.4 21 27 Z" />
      <rect x="66.5" y="37.5" width="6.5" height="6" rx="2" />
      <rect x="24" y="46" width="8" height="30" rx="4" />
      <rect x="54" y="46" width="8" height="30" rx="4" />
      <rect x="7" y="42" width="21" height="38" rx="9.5" />
      <rect x="58" y="42" width="21" height="38" rx="9.5" />
      <path d="M11.5 74 H14" {...detail} />
    </Svg>
  );
}

function OverEar() {
  return (
    <Svg w={86} h={86} label="Headphones">
      <path d="M11 50 C11 24 24.6 6 43 6 C61.4 6 75 24 75 50 L68.5 50 C68.5 28 58 13 43 13 C28 13 17.5 28 17.5 50 Z" />
      <ellipse cx="26.5" cy="61" rx="5" ry="15" />
      <ellipse cx="59.5" cy="61" rx="5" ry="15" />
      <ellipse cx="16.5" cy="61" rx="12" ry="17" />
      <ellipse cx="69.5" cy="61" rx="12" ry="17" />
      <circle cx="16.5" cy="61" r="5.5" {...detail} />
      <circle cx="69.5" cy="61" r="5.5" {...detail} />
    </Svg>
  );
}

/* ── Public API ───────────────────────────────────────── */

export function isSingle(assetKey: string | undefined): boolean {
  return assetKey === "airpods_max" || assetKey === "beats_overear";
}

export function DeviceArt({ assetKey, part, led }: { assetKey?: string; part: Part; led?: boolean }) {
  const key = assetKey || "airpods_pro";
  if (part === "single") return key === "beats_overear" ? <OverEar /> : <Max />;

  if (key === "beats_inear") {
    if (part === "case") return <Case w={60} h={38} r={19} seam={13} led={led} />;
    return <BeatsBud mirror={part === "right"} />;
  }
  if (key === "airpods_open") {
    if (part === "case") return <Case w={56} h={48} r={17} seam={15} led={led} />;
    return <OpenBud mirror={part === "right"} />;
  }
  if (part === "case") return <Case w={62} h={48} r={15} seam={17} led={led} />;
  return <ProBud mirror={part === "right"} />;
}
