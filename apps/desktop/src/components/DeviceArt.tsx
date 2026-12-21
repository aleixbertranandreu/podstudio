/**
 * PodStudio's own line-art device illustrations.
 *
 * Drawn 1:1 in display pixels so the 1.5px stroke stays crisp; shapes are
 * layered back-to-front with an opaque fill so overlaps occlude cleanly, and
 * a soft two-tone gradient gives them volume. Colours come from theme tokens
 * (--c-illo*), so every model renders the same in light and dark, with no
 * third-party imagery or logos. Proportions follow each product's published
 * dimensions; buds are drawn larger than their cases so detail stays legible.
 */
import { ReactNode, createContext, useContext, useId } from "react";

export type Part = "left" | "right" | "case" | "single";

/** Illustration family, chosen from the product id (falls back to the asset key). */
export type ArtFamily =
  | "airpods"
  | "airpods_open"
  | "airpods_pro"
  | "airpods_max"
  | "beats_fit"
  | "beats_buds"
  | "powerbeats_pro"
  | "beats_wired"
  | "beats_studio"
  | "beats_solo";

const BY_PRODUCT: Record<number, ArtFamily> = {
  0x2002: "airpods",
  0x200f: "airpods",
  0x2013: "airpods_open",
  0x2019: "airpods_open",
  0x201b: "airpods_open",
  0x200e: "airpods_pro",
  0x2014: "airpods_pro",
  0x2024: "airpods_pro",
  0x2027: "airpods_pro",
  0x200a: "airpods_max",
  0x201f: "airpods_max",
  0x2012: "beats_fit",
  0x2011: "beats_buds",
  0x2016: "beats_buds",
  0x2026: "beats_buds",
  0x200b: "powerbeats_pro",
  0x2028: "powerbeats_pro",
  0x2003: "beats_wired",
  0x2005: "beats_wired",
  0x200d: "beats_wired",
  0x2010: "beats_wired",
  0x2009: "beats_studio",
  0x2017: "beats_studio",
  0x2006: "beats_solo",
  0x200c: "beats_solo",
  0x2025: "beats_solo",
};

const BY_ASSET: Record<string, ArtFamily> = {
  airpods_pro: "airpods_pro",
  airpods_open: "airpods_open",
  airpods_max: "airpods_max",
  beats_inear: "beats_fit",
  beats_overear: "beats_studio",
};

export function artFamily(productId?: string | number | null, assetKey?: string | null): ArtFamily {
  const pid = typeof productId === "number" ? productId : productId ? parseInt(productId, 16) : NaN;
  return BY_PRODUCT[pid] ?? BY_ASSET[assetKey ?? ""] ?? "airpods_pro";
}

/** One-piece devices: a single illustration and battery. */
export function isSingle(family: ArtFamily): boolean {
  return family === "airpods_max" || family === "beats_studio" || family === "beats_solo" || family === "beats_wired";
}

/* ── Drawing primitives ───────────────────────────────── */

const ShadeId = createContext("");

const line = {
  stroke: "var(--c-illo-line)",
  strokeWidth: 1.5,
  strokeLinejoin: "round" as const,
  strokeLinecap: "round" as const,
};
const detail = { fill: "none", stroke: "var(--c-illo-detail)", strokeWidth: 1.5, strokeLinecap: "round" as const };
const dot = { fill: "var(--c-illo-detail)", stroke: "none" };

/** A solid, shaded body part. */
function Body(props: React.SVGProps<SVGPathElement> & { d: string }) {
  const id = useContext(ShadeId);
  return <path fill={`url(#${id})`} {...line} {...props} />;
}

function Svg({ w, h, mirror, label, children }: { w: number; h: number; mirror?: boolean; label: string; children: ReactNode }) {
  const id = `shade${useId().replace(/:/g, "")}`;
  return (
    <svg width={w} height={h} viewBox={`0 0 ${w} ${h}`} role="img" aria-label={label} className="block overflow-visible">
      <defs>
        <linearGradient id={id} x1="0" y1="0" x2="1" y2="1">
          <stop offset="0.35" style={{ stopColor: "var(--c-illo)" }} />
          <stop offset="1" style={{ stopColor: "var(--c-illo-shade)" }} />
        </linearGradient>
      </defs>
      <ShadeId.Provider value={id}>
        <g transform={mirror ? `translate(${w} 0) scale(-1 1)` : undefined}>{children}</g>
      </ShadeId.Provider>
    </svg>
  );
}

const budLabel = (mirror?: boolean) => (mirror ? "Right earbud" : "Left earbud");

/** Rounded rectangle as a path, so it takes the same shading as other bodies. */
const rrect = (x: number, y: number, w: number, h: number, r: number) =>
  `M${x + r} ${y} H${x + w - r} A${r} ${r} 0 0 1 ${x + w} ${y + r} V${y + h - r} A${r} ${r} 0 0 1 ${x + w - r} ${y + h} H${x + r} A${r} ${r} 0 0 1 ${x} ${y + h - r} V${y + r} A${r} ${r} 0 0 1 ${x + r} ${y} Z`;

const ellipse = (cx: number, cy: number, rx: number, ry: number) =>
  `M${cx - rx} ${cy} A${rx} ${ry} 0 1 0 ${cx + rx} ${cy} A${rx} ${ry} 0 1 0 ${cx - rx} ${cy} Z`;

/* ── AirPods buds ─────────────────────────────────────── */

/** Stem from (x, top) to `bottom`, `w` wide at the head, slightly tapered. */
function Stem({ x, top, bottom, w, cap }: { x: number; top: number; bottom: number; w: number; cap?: boolean }) {
  const r = (w - 1) / 2;
  const cx = x + w / 2;
  return (
    <>
      <Body d={`M${x} ${top} L${x + 0.6} ${bottom - r} C${x + 0.7} ${bottom - 0.6} ${cx - r * 0.6} ${bottom} ${cx} ${bottom} C${cx + r * 0.6} ${bottom} ${x + w - 0.7} ${bottom - 0.6} ${x + w - 0.6} ${bottom - r} L${x + w} ${top + 2} Z`} />
      {cap && <path d={`M${x + 1.8} ${bottom - 3.4} H${x + w - 1.8}`} {...detail} />}
    </>
  );
}

/*
 * AirPods buds, left side (the right is mirrored). Seen from the front as in
 * the iPhone battery view: the stem hangs straight down from the outer,
 * lower edge of an egg-shaped head, and the speaker (or ear tip) faces
 * inward and slightly down, towards the other bud.
 */

/** AirPods (1st and 2nd generation): smooth head, long stem. */
function ClassicBud({ mirror }: { mirror?: boolean }) {
  return (
    <Svg w={36} h={64} mirror={mirror} label={budLabel(mirror)}>
      <Stem x={8.6} top={19} bottom={62.2} w={7.6} cap />
      <Body d="M7.6 18.6 C4.8 13.4 6.4 6.6 11.8 3.8 C17.2 1 24.4 2.4 27.6 7.4 C30 11.2 29.4 16 26.2 19 C23 22 18.4 24 14.4 24.2 C11.4 24.4 9 22 7.6 18.6 Z" />
      <path d={ellipse(25.4, 15.6, 2.4, 4.2)} transform="rotate(38 25.4 15.6)" {...dot} />
      <path d="M12.2 7.4 L14.6 6.2" {...detail} />
    </Svg>
  );
}

/** AirPods 3 and 4: fuller contoured head, shorter stem with a press sensor. */
function OpenBud({ mirror }: { mirror?: boolean }) {
  return (
    <Svg w={38} h={58} mirror={mirror} label={budLabel(mirror)}>
      <Stem x={9} top={22} bottom={56.4} w={7.8} cap />
      <path d="M12.9 31 V37" {...detail} />
      <Body d="M7.8 21.4 C4.6 15.6 6.4 7.6 12.6 4.2 C18.8 0.8 27.4 2.4 31 8.4 C33.6 12.8 32.8 18.4 29 21.8 C25.4 25 20.2 27.2 15.6 27.4 C12.2 27.6 9.4 24.8 7.8 21.4 Z" />
      <path d={ellipse(27.6, 17.6, 2.8, 5.2)} transform="rotate(40 27.6 17.6)" {...dot} />
      <path d="M12.8 8.4 L15.6 6.8" {...detail} />
    </Svg>
  );
}

/** AirPods Pro: compact head, silicone ear tip angled inward, short stem. */
function ProBud({ mirror }: { mirror?: boolean }) {
  return (
    <Svg w={42} h={56} mirror={mirror} label={budLabel(mirror)}>
      <Stem x={8.8} top={22} bottom={54.6} w={8} cap />
      <path d="M12.8 29.5 V36.5" {...detail} />
      <g transform="translate(25.4 17.6) rotate(32)">
        <Body d="M-1 -6.6 C2.8 -7.2 7.6 -6.2 9.6 -4.2 C11.4 -2.4 11.4 2.4 9.6 4.2 C7.6 6.2 2.8 7.2 -1 6.6 Z" />
        <path d={ellipse(9.4, 0, 1.6, 3.8)} {...dot} />
        <path d="M5.4 -6 C6.4 -2 6.4 2 5.4 6" {...detail} />
      </g>
      <Body d="M7.6 20.6 C4.8 15 6.6 7.4 12.6 4.4 C18.6 1.4 26.2 3.2 29 8.6 C31 12.6 29.8 17.4 26.4 20.2 C23.2 22.8 18.6 25 14.4 25.2 C11.4 25.4 9 23.6 7.6 20.6 Z" />
      <path d="M12.4 8.2 L15.4 6.6" {...detail} />
    </Svg>
  );
}

/* ── Beats buds ───────────────────────────────────────── */

/** Beats Fit Pro: rounded body, flexible wing tip, angled ear tip. */
function FitBud({ mirror }: { mirror?: boolean }) {
  return (
    <Svg w={44} h={46} mirror={mirror} label={budLabel(mirror)}>
      <Body d="M10.6 17 C7.2 9.4 10.8 2.4 18.4 1.4 C23.8 0.8 27.6 3.6 27.4 8 C27.2 10.6 25.4 12 23 12.4 C24.4 9.4 23.2 6.6 20 6.4 C15.6 6.2 13.2 10.6 15 15.6 Z" />
      <Body d="M4.8 26.4 C4.8 16.4 11.4 9.8 20.8 9.8 C30 9.8 36 15.8 36 24.4 C36 34 29.4 41 20.4 41 C11.4 41 4.8 35 4.8 26.4 Z" />
      <Body d={ellipse(34, 23.4, 5.8, 7.2)} transform="rotate(-10 34 23.4)" />
      <path d={ellipse(34.6, 23.3, 2.1, 3.1)} transform="rotate(-10 34.6 23.3)" {...dot} />
      <circle cx="19.4" cy="26" r="6.6" {...detail} />
    </Svg>
  );
}

/** Studio Buds, Studio Buds + and Solo Buds: stemless, with a large oval button face. */
function StemlessBud({ mirror }: { mirror?: boolean }) {
  return (
    <Svg w={44} h={42} mirror={mirror} label={budLabel(mirror)}>
      <Body d="M4.4 22.6 C4.4 12.4 11.2 5 20.4 5 C29.2 5 34.6 11.4 34.6 20 C34.6 30.2 27.6 37.4 18.8 37.4 C10.4 37.4 4.4 31 4.4 22.6 Z" />
      <Body d={ellipse(33, 19.6, 5.8, 7.2)} transform="rotate(-10 33 19.6)" />
      <path d={ellipse(33.6, 19.5, 2.1, 3.1)} transform="rotate(-10 33.6 19.5)" {...dot} />
      <path d={ellipse(18.4, 21.6, 8.2, 10.2)} transform="rotate(-8 18.4 21.6)" {...detail} />
    </Svg>
  );
}

/** Powerbeats Pro: an ear hook arching from the body over and behind the ear. */
function HookBud({ mirror }: { mirror?: boolean }) {
  return (
    <Svg w={48} h={60} mirror={mirror} label={budLabel(mirror)}>
      <Body d="M11 30.6 C7.6 17.4 14.6 3.2 28 2.8 C40.8 2.6 47.6 12.4 46.4 24.4 C45.6 32.6 42.2 40.2 38.4 46.4 C37.6 47.8 35.6 47.4 35.8 45.8 C39.2 39.8 42 32.4 42.6 24.2 C43.6 14.2 38.2 7.2 28.2 7.4 C17.8 7.8 12.8 18.2 15.2 29.2 Z" />
      <path d="M24.4 5.1 C27 4.8 29.8 4.9 32.2 5.5" {...detail} />
      <Body d={rrect(3.6, 27, 24.4, 31, 11)} transform="rotate(-8 15.8 42.5)" />
      <Body d={ellipse(29, 40, 5.2, 6.6)} transform="rotate(-10 29 40)" />
      <path d={ellipse(29.6, 39.9, 1.9, 2.8)} transform="rotate(-10 29.6 39.9)" {...dot} />
      <path d={ellipse(15.2, 43, 6, 7.4)} transform="rotate(-8 15.2 43)" {...detail} />
    </Svg>
  );
}

/* ── Cases ────────────────────────────────────────────── */

function Case({ w, h, r, seam, led }: { w: number; h: number; r: number; seam: number; led?: boolean }) {
  return (
    <Svg w={w} h={h} label="Charging case">
      <Body d={rrect(0.75, 0.75, w - 1.5, h - 1.5, r)} />
      <path d={`M1.2 ${seam} H${w - 1.2}`} {...detail} />
      <path d={`M${w / 2 - 5} ${seam - 2.8} H${w / 2 + 5}`} {...detail} />
      <circle cx={w / 2} cy={seam + (h - seam) * 0.45} r="1.6" fill={led ? "var(--c-ok)" : "var(--c-illo-detail)"} />
    </Svg>
  );
}

const CASES: Record<Exclude<ArtFamily, "airpods_max" | "beats_studio" | "beats_solo" | "beats_wired">, Parameters<typeof Case>[0]> = {
  airpods: { w: 42, h: 52, r: 12, seam: 15 },
  airpods_open: { w: 54, h: 46, r: 17, seam: 15 },
  airpods_pro: { w: 62, h: 47, r: 15, seam: 17 },
  beats_fit: { w: 58, h: 44, r: 20, seam: 14 },
  beats_buds: { w: 62, h: 36, r: 18, seam: 12.5 },
  powerbeats_pro: { w: 64, h: 46, r: 16, seam: 21 },
};

/* ── One-piece ────────────────────────────────────────── */

/** AirPods Max: mesh canopy, steel arms, rectangular cups, Digital Crown. */
function Max() {
  return (
    <Svg w={86} h={86} label="Headphones">
      <path d="M18 47 V30 C18 15 29 5.5 43 5.5 C57 5.5 68 15 68 30 V47" fill="none" {...line} />
      <Body d="M21 27 C22.4 15.4 31.4 9.4 43 9.4 C54.6 9.4 63.6 15.4 65 27 C60.6 20.4 53 16.8 43 16.8 C33 16.8 25.4 20.4 21 27 Z" />
      <Body d={rrect(66.5, 37.5, 6.5, 6, 2)} />
      <Body d={rrect(24, 46, 8, 30, 4)} />
      <Body d={rrect(54, 46, 8, 30, 4)} />
      <Body d={rrect(7, 42, 21, 38, 9.5)} />
      <Body d={rrect(58, 42, 21, 38, 9.5)} />
      <path d="M11.5 74 H14" {...detail} />
    </Svg>
  );
}

/** Beats Studio³ / Studio Pro: padded band, large oval over-ear cups. */
function StudioOverEar() {
  return (
    <Svg w={86} h={86} label="Headphones">
      <Body d="M11 50 C11 24 24.6 6 43 6 C61.4 6 75 24 75 50 L68.5 50 C68.5 28 58 13 43 13 C28 13 17.5 28 17.5 50 Z" />
      <path d="M26 15.4 C31 11.8 36.8 10 43 10 C49.2 10 55 11.8 60 15.4" {...detail} />
      <Body d={ellipse(26.5, 61, 5, 15)} />
      <Body d={ellipse(59.5, 61, 5, 15)} />
      <Body d={ellipse(16.5, 61, 12, 17)} />
      <Body d={ellipse(69.5, 61, 12, 17)} />
      <circle cx="16.5" cy="61" r="5.5" {...detail} />
      <circle cx="69.5" cy="61" r="5.5" {...detail} />
    </Svg>
  );
}

/** Beats Solo: slimmer band with hinges, round on-ear cups. */
function SoloOnEar() {
  return (
    <Svg w={86} h={86} label="Headphones">
      <Body d="M14 52 C14 26 26.4 8 43 8 C59.6 8 72 26 72 52 L66.6 52 C66.6 30 57 14 43 14 C29 14 19.4 30 19.4 52 Z" />
      <path d="M17.2 38 H20.6 M65.4 38 H68.8" {...detail} />
      <Body d={ellipse(25.4, 63, 4.2, 12)} />
      <Body d={ellipse(60.6, 63, 4.2, 12)} />
      <Body d={ellipse(17, 63, 11, 13)} />
      <Body d={ellipse(69, 63, 11, 13)} />
      <circle cx="17" cy="63" r="4.6" {...detail} />
      <circle cx="69" cy="63" r="4.6" {...detail} />
    </Svg>
  );
}

/** BeatsX, Beats Flex, Powerbeats³ and 4: buds on short cables from a hanging neckband. */
function Neckband() {
  const band = "M22 48 C22 64 30.4 76 43 76 C55.6 76 64 64 64 48";
  const bud = (cx: number, flip: boolean) => (
    <g transform={flip ? `translate(${2 * cx} 0) scale(-1 1)` : undefined}>
      <Body d={ellipse(cx, 13, 7.6, 7)} />
      <Body d={ellipse(cx - 7.2, 11.6, 3.4, 4.4)} transform={`rotate(12 ${cx - 7.2} 11.6)`} />
      <path d={ellipse(cx - 7.6, 11.5, 1.2, 1.9)} transform={`rotate(12 ${cx - 7.6} 11.5)`} {...dot} />
      <circle cx={cx} cy={13} r={3.4} {...detail} />
    </g>
  );
  return (
    <Svg w={86} h={86} label="Earphones">
      <path d={band} fill="none" {...line} strokeWidth={6.5} />
      <path d={band} fill="none" stroke="var(--c-illo)" strokeWidth={3.5} strokeLinecap="round" />
      <path d="M22 30 C22 25 22 22 22 20 M64 30 C64 25 64 22 64 20" fill="none" {...line} />
      <Body d={rrect(17.5, 29, 9, 21, 4.5)} />
      <Body d={rrect(59.5, 29, 9, 21, 4.5)} />
      <path d="M22 35 V39" {...detail} />
      {bud(22, true)}
      {bud(64, false)}
    </Svg>
  );
}

/* ── Public API ───────────────────────────────────────── */

export function DeviceArt({ family, part, led }: { family: ArtFamily; part: Part; led?: boolean }) {
  switch (family) {
    case "airpods_max":
      return <Max />;
    case "beats_studio":
      return <StudioOverEar />;
    case "beats_solo":
      return <SoloOnEar />;
    case "beats_wired":
      return <Neckband />;
  }
  if (part === "case" || part === "single") return <Case {...CASES[family]} led={led} />;
  const mirror = part === "right";
  switch (family) {
    case "airpods":
      return <ClassicBud mirror={mirror} />;
    case "airpods_open":
      return <OpenBud mirror={mirror} />;
    case "beats_fit":
      return <FitBud mirror={mirror} />;
    case "beats_buds":
      return <StemlessBud mirror={mirror} />;
    case "powerbeats_pro":
      return <HookBud mirror={mirror} />;
    default:
      return <ProBud mirror={mirror} />;
  }
}
