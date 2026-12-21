/**
 * Vector illustrations for the 10 supported AirPods and Beats families.
 *
 * Shapes are layered back-to-front with opaque shaded fills and drawn in
 * display pixels. All colours read CSS tokens (`--c-illo-*`, `--c-ok`) so
 * every family adapts to light and dark themes without external images.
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
  airpods: "airpods",
  airpods_pro: "airpods_pro",
  airpods_open: "airpods_open",
  airpods_max: "airpods_max",
  beats_fit: "beats_fit",
  beats_buds: "beats_buds",
  powerbeats_pro: "powerbeats_pro",
  beats_wired: "beats_wired",
  beats_studio: "beats_studio",
  beats_solo: "beats_solo",
  beats_inear: "beats_fit",
  beats_overear: "beats_studio",
};

export function artFamily(productId?: string | number | null, assetKey?: string | null): ArtFamily {
  const pid = typeof productId === "number" ? productId : productId ? parseInt(productId, 16) : NaN;
  return BY_PRODUCT[pid] ?? BY_ASSET[assetKey ?? ""] ?? "airpods_pro";
}

/** One-piece devices: a single illustration and battery. */
export function isSingle(family: ArtFamily): boolean {
  return (
    family === "airpods_max" ||
    family === "beats_studio" ||
    family === "beats_solo" ||
    family === "beats_wired"
  );
}

/* ── Material tokens ──────────────────────────────────── */

type Material = "light" | "metal" | "dark";

interface MaterialTokens {
  stop0: string;
  stop1: string;
  stop2: string;
  line: string;
  detail: string;
  mesh: string;
  spec: string;
}

const MATERIALS: Record<Material, MaterialTokens> = {
  light: {
    stop0: "var(--c-illo-light-0)",
    stop1: "var(--c-illo-light-1)",
    stop2: "var(--c-illo-light-2)",
    line: "var(--c-illo-light-line)",
    detail: "var(--c-illo-light-detail)",
    mesh: "var(--c-illo-light-mesh)",
    spec: "var(--c-illo-light-spec)",
  },
  metal: {
    stop0: "var(--c-illo-metal-0)",
    stop1: "var(--c-illo-metal-1)",
    stop2: "var(--c-illo-metal-2)",
    line: "var(--c-illo-metal-line)",
    detail: "var(--c-illo-metal-detail)",
    mesh: "var(--c-illo-light-mesh)",
    spec: "var(--c-illo-metal-spec)",
  },
  dark: {
    stop0: "var(--c-illo-dark-0)",
    stop1: "var(--c-illo-dark-1)",
    stop2: "var(--c-illo-dark-2)",
    line: "var(--c-illo-dark-line)",
    detail: "var(--c-illo-dark-detail)",
    mesh: "var(--c-illo-dark-mesh)",
    spec: "var(--c-illo-dark-spec)",
  },
};

const MatCtx = createContext<{ id: string; mat: MaterialTokens }>({
  id: "",
  mat: MATERIALS.light,
});

function Body(props: React.SVGProps<SVGPathElement> & { d: string }) {
  const { id, mat } = useContext(MatCtx);
  return (
    <path
      fill={`url(#${id})`}
      stroke={mat.line}
      strokeWidth={1.15}
      strokeLinejoin="round"
      strokeLinecap="round"
      {...props}
    />
  );
}

function DetailPath(props: React.SVGProps<SVGPathElement>) {
  const { mat } = useContext(MatCtx);
  return (
    <path
      fill="none"
      stroke={mat.detail}
      strokeWidth={1.35}
      strokeLinecap="round"
      {...props}
    />
  );
}

function DetailCircle(props: React.SVGProps<SVGCircleElement>) {
  const { mat } = useContext(MatCtx);
  return <circle fill="none" stroke={mat.detail} strokeWidth={1.35} {...props} />;
}

function MeshPath(props: React.SVGProps<SVGPathElement>) {
  const { mat } = useContext(MatCtx);
  return <path fill={mat.mesh} stroke="none" {...props} />;
}

function SpecPath(props: React.SVGProps<SVGPathElement>) {
  const { mat } = useContext(MatCtx);
  return (
    <path
      fill="none"
      stroke={mat.spec}
      strokeWidth={2}
      strokeLinecap="round"
      {...props}
    />
  );
}

function Svg({
  w,
  h,
  material,
  mirror,
  label,
  children,
}: {
  w: number;
  h: number;
  material: Material;
  mirror?: boolean;
  label: string;
  children: ReactNode;
}) {
  const id = `mat${useId().replace(/:/g, "")}`;
  const mat = MATERIALS[material];
  return (
    <svg
      width={w}
      height={h}
      viewBox={`0 0 ${w} ${h}`}
      role="img"
      aria-label={label}
      className="block overflow-visible illo-drop"
    >
      <defs>
        <linearGradient id={id} x1="0.12" y1="0.06" x2="0.88" y2="0.96">
          <stop offset="0%" style={{ stopColor: mat.stop0 }} />
          <stop offset="52%" style={{ stopColor: mat.stop1 }} />
          <stop offset="100%" style={{ stopColor: mat.stop2 }} />
        </linearGradient>
      </defs>
      <MatCtx.Provider value={{ id, mat }}>
        <g transform={mirror ? `translate(${w} 0) scale(-1 1)` : undefined}>{children}</g>
      </MatCtx.Provider>
    </svg>
  );
}

const budLabel = (mirror?: boolean) => (mirror ? "Right earbud" : "Left earbud");

const rrect = (x: number, y: number, w: number, h: number, r: number) =>
  `M${x + r} ${y} H${x + w - r} A${r} ${r} 0 0 1 ${x + w} ${y + r} V${y + h - r} A${r} ${r} 0 0 1 ${x + w - r} ${y + h} H${x + r} A${r} ${r} 0 0 1 ${x} ${y + h - r} V${y + r} A${r} ${r} 0 0 1 ${x + r} ${y} Z`;

const ellipse = (cx: number, cy: number, rx: number, ry: number) =>
  `M${cx - rx} ${cy} A${rx} ${ry} 0 1 0 ${cx + rx} ${cy} A${rx} ${ry} 0 1 0 ${cx - rx} ${cy} Z`;

/* ── AirPods buds ─────────────────────────────────────── */

/** Tapered stem dropping from the outer underside of the head. */
function Stem({ x, top, bottom, w, cap }: { x: number; top: number; bottom: number; w: number; cap?: boolean }) {
  const r = (w - 1) / 2;
  const cx = x + w / 2;
  return (
    <>
      <Body
        d={`M${x} ${top} L${x + 0.6} ${bottom - r} C${x + 0.7} ${bottom - 0.6} ${cx - r * 0.6} ${bottom} ${cx} ${bottom} C${cx + r * 0.6} ${bottom} ${x + w - 0.7} ${bottom - 0.6} ${x + w - 0.6} ${bottom - r} L${x + w} ${top + 2} Z`}
      />
      {cap && <DetailPath d={`M${x + 1.8} ${bottom - 3.2} H${x + w - 1.8}`} />}
    </>
  );
}

/** AirPods 1 / 2: slim head, long stem, inward-facing speaker grille. */
function ClassicBud({ mirror }: { mirror?: boolean }) {
  return (
    <Svg w={40} h={68} material="light" mirror={mirror} label={budLabel(mirror)}>
      <g transform="scale(1.08)">
        <Stem x={8.6} top={19} bottom={61} w={7.6} cap />
        <Body d="M7.6 18.6 C4.8 13.4 6.4 6.6 11.8 3.8 C17.2 1 24.4 2.4 27.6 7.4 C30 11.2 29.4 16 26.2 19 C23 22 18.4 24 14.4 24.2 C11.4 24.4 9 22 7.6 18.6 Z" />
        <MeshPath d={ellipse(25.4, 15.6, 2.5, 4.3)} transform="rotate(38 25.4 15.6)" />
        <SpecPath d="M10.5 7.2 C14 4.2 19.8 3.8 23.4 6.4" strokeWidth={2.1} />
        <MeshPath d={ellipse(14.5, 9.6, 2.2, 1.0)} transform="rotate(-24 14.5 9.6)" opacity={0.85} />
      </g>
    </Svg>
  );
}

/** AirPods 3 / 4: fuller head, shorter stem with force sensor, angled grille. */
function OpenBud({ mirror }: { mirror?: boolean }) {
  return (
    <Svg w={42} h={64} material="light" mirror={mirror} label={budLabel(mirror)}>
      <g transform="scale(1.1)">
        <Stem x={9} top={22} bottom={56.4} w={7.8} cap />
        <DetailPath d="M12.9 31 V37" />
        <Body d="M7.8 21.4 C4.6 15.6 6.4 7.6 12.6 4.2 C18.8 0.8 27.4 2.4 31 8.4 C33.6 12.8 32.8 18.4 29 21.8 C25.4 25 20.2 27.2 15.6 27.4 C12.2 27.6 9.4 24.8 7.8 21.4 Z" />
        <MeshPath d={ellipse(27.6, 17.6, 3.0, 5.4)} transform="rotate(40 27.6 17.6)" />
        <SpecPath d="M11.6 7.6 C15.8 4.4 22.8 4.2 26.6 7.2" strokeWidth={2.2} />
        <MeshPath d={ellipse(15.2, 10.6, 2.4, 1.1)} transform="rotate(-24 15.2 10.6)" opacity={0.85} />
      </g>
    </Svg>
  );
}

/** AirPods Pro 1 / 2 / 3: compact tilted head, silicone ear tip facing inward, short stem. */
function ProBud({ mirror }: { mirror?: boolean }) {
  return (
    <Svg w={46} h={62} material="light" mirror={mirror} label={budLabel(mirror)}>
      <g transform="scale(1.1)">
        <Stem x={8.8} top={22} bottom={54.6} w={8} cap />
        <DetailPath d="M12.8 29.5 V36.5" />
        <g transform="translate(25.4 17.6) rotate(32)">
          <Body d="M-1 -6.6 C2.8 -7.2 7.6 -6.2 9.6 -4.2 C11.4 -2.4 11.4 2.4 9.6 4.2 C7.6 6.2 2.8 7.2 -1 6.6 Z" />
          <MeshPath d={ellipse(9.4, 0, 1.7, 3.9)} />
          <DetailPath d="M5.4 -6 C6.4 -2 6.4 2 5.4 6" />
        </g>
        <Body d="M7.6 20.6 C4.8 15 6.6 7.4 12.6 4.4 C18.6 1.4 26.2 3.2 29 8.6 C31 12.6 29.8 17.4 26.4 20.2 C23.2 22.8 18.6 25 14.4 25.2 C11.4 25.4 9 23.6 7.6 20.6 Z" />
        <SpecPath d="M11.2 6.8 C15.2 4.0 21.6 3.8 25.0 6.4" strokeWidth={2.1} />
        <MeshPath d={ellipse(14.5, 8.8, 2.5, 1.05)} transform="rotate(-24 14.5 8.8)" opacity={0.85} />
      </g>
    </Svg>
  );
}

/* ── Beats buds ───────────────────────────────────────── */

/** Beats Fit Pro: rounded body, wing tip, angled ear tip. */
function FitBud({ mirror }: { mirror?: boolean }) {
  return (
    <Svg w={50} h={52} material="dark" mirror={mirror} label={budLabel(mirror)}>
      <g transform="scale(1.12)">
        <Body d="M10.6 17 C7.2 9.4 10.8 2.4 18.4 1.4 C23.8 0.8 27.6 3.6 27.4 8 C27.2 10.6 25.4 12 23 12.4 C24.4 9.4 23.2 6.6 20 6.4 C15.6 6.2 13.2 10.6 15 15.6 Z" />
        <Body d="M4.8 26.4 C4.8 16.4 11.4 9.8 20.8 9.8 C30 9.8 36 15.8 36 24.4 C36 34 29.4 41 20.4 41 C11.4 41 4.8 35 4.8 26.4 Z" />
        <Body d={ellipse(34, 23.4, 5.8, 7.2)} transform="rotate(-10 34 23.4)" />
        <MeshPath d={ellipse(34.6, 23.3, 2.2, 3.2)} transform="rotate(-10 34.6 23.3)" />
        <DetailCircle cx="19.4" cy="26" r="6.6" />
        <SpecPath d="M11 16 C15 12.8 22 12.2 26.5 14.4" strokeWidth={1.4} />
      </g>
    </Svg>
  );
}

/** Studio Buds, Studio Buds + and Solo Buds: stemless body with oval button face. */
function StemlessBud({ mirror }: { mirror?: boolean }) {
  return (
    <Svg w={50} h={48} material="dark" mirror={mirror} label={budLabel(mirror)}>
      <g transform="scale(1.12)">
        <Body d="M4.4 22.6 C4.4 12.4 11.2 5 20.4 5 C29.2 5 34.6 11.4 34.6 20 C34.6 30.2 27.6 37.4 18.8 37.4 C10.4 37.4 4.4 31 4.4 22.6 Z" />
        <Body d={ellipse(33, 19.6, 5.8, 7.2)} transform="rotate(-10 33 19.6)" />
        <MeshPath d={ellipse(33.6, 19.5, 2.2, 3.2)} transform="rotate(-10 33.6 19.5)" />
        <DetailPath d={ellipse(18.4, 21.6, 8.2, 10.2)} transform="rotate(-8 18.4 21.6)" />
        <SpecPath d="M10.4 10.8 C14.6 7.8 21.4 7.4 25.8 9.6" strokeWidth={1.4} />
      </g>
    </Svg>
  );
}

/** Powerbeats Pro: ear hook arching from the housing over and behind the ear. */
function HookBud({ mirror }: { mirror?: boolean }) {
  return (
    <Svg w={52} h={64} material="dark" mirror={mirror} label={budLabel(mirror)}>
      <g transform="scale(1.06)">
        <Body d="M11 30.6 C7.6 17.4 14.6 3.2 28 2.8 C40.8 2.6 47.6 12.4 46.4 24.4 C45.6 32.6 42.2 40.2 38.4 46.4 C37.6 47.8 35.6 47.4 35.8 45.8 C39.2 39.8 42 32.4 42.6 24.2 C43.6 14.2 38.2 7.2 28.2 7.4 C17.8 7.8 12.8 18.2 15.2 29.2 Z" />
        <DetailPath d="M24.4 5.1 C27 4.8 29.8 4.9 32.2 5.5" />
        <Body d={rrect(3.6, 27, 24.4, 31, 11)} transform="rotate(-8 15.8 42.5)" />
        <Body d={ellipse(29, 40, 5.2, 6.6)} transform="rotate(-10 29 40)" />
        <MeshPath d={ellipse(29.6, 39.9, 2.0, 2.9)} transform="rotate(-10 29.6 39.9)" />
        <DetailPath d={ellipse(15.2, 43, 6, 7.4)} transform="rotate(-8 15.2 43)" />
        <SpecPath d="M8.8 31.8 C12.4 29.4 17.6 29.2 21.4 30.8" strokeWidth={1.3} />
      </g>
    </Svg>
  );
}

/* ── Cases ────────────────────────────────────────────── */

function Case({
  w,
  h,
  r,
  seam,
  material,
  led,
}: {
  w: number;
  h: number;
  r: number;
  seam: number;
  material: Material;
  led?: boolean;
}) {
  const mat = MATERIALS[material];
  return (
    <Svg w={w} h={h} material={material} label="Charging case">
      <Body d={rrect(0.75, 0.75, w - 1.5, h - 1.5, r)} />
      <DetailPath d={`M1.4 ${seam} H${w - 1.4}`} />
      <DetailPath d={`M${w / 2 - 6} ${seam - 3} H${w / 2 + 6}`} />
      <circle
        cx={w / 2}
        cy={seam + (h - seam) * 0.44}
        r="2"
        fill={led ? "var(--c-ok)" : mat.detail}
      />
    </Svg>
  );
}

const CASES: Record<
  Exclude<ArtFamily, "airpods_max" | "beats_studio" | "beats_solo" | "beats_wired">,
  Omit<Parameters<typeof Case>[0], "led">
> = {
  airpods: { w: 46, h: 56, r: 13, seam: 16, material: "light" },
  airpods_open: { w: 58, h: 50, r: 18, seam: 16, material: "light" },
  airpods_pro: { w: 66, h: 50, r: 16, seam: 18, material: "light" },
  beats_fit: { w: 62, h: 48, r: 21, seam: 15, material: "dark" },
  beats_buds: { w: 66, h: 40, r: 19, seam: 13.5, material: "dark" },
  powerbeats_pro: { w: 66, h: 50, r: 17, seam: 22, material: "dark" },
};

/* ── One-piece headphones ─────────────────────────────── */

/** AirPods Max: mesh canopy, headband arms, rectangular cups, Digital Crown. */
function Max() {
  return (
    <Svg w={92} h={88} material="metal" label="AirPods Max">
      <g transform="translate(3 1)">
        <path
          d="M18 47 V30 C18 15 29 5.5 43 5.5 C57 5.5 68 15 68 30 V47"
          fill="none"
          stroke="var(--c-illo-metal-band)"
          strokeWidth={4.2}
          strokeLinecap="round"
        />
        <path
          d="M21 27 C22.4 15.4 31.4 9.4 43 9.4 C54.6 9.4 63.6 15.4 65 27 C60.6 20.4 53 16.8 43 16.8 C33 16.8 25.4 20.4 21 27 Z"
          fill="var(--c-illo-metal-canopy)"
          stroke="var(--c-illo-metal-line)"
          strokeWidth={1}
        />
        <Body d={rrect(66.5, 37.5, 6.8, 6.2, 2.2)} />
        <path
          d={rrect(24, 46, 8, 30, 4)}
          fill="var(--c-illo-metal-canopy)"
          stroke="var(--c-illo-metal-line)"
          strokeWidth={1}
        />
        <path
          d={rrect(54, 46, 8, 30, 4)}
          fill="var(--c-illo-metal-canopy)"
          stroke="var(--c-illo-metal-line)"
          strokeWidth={1}
        />
        <Body d={rrect(7, 42, 21, 38, 9.5)} />
        <Body d={rrect(58, 42, 21, 38, 9.5)} />
        <SpecPath d="M12 49 V72 M74 49 V72" strokeWidth={2} />
      </g>
    </Svg>
  );
}

/** Beats Studio: wide headband and oval over-ear cups. */
function StudioOverEar() {
  return (
    <Svg w={92} h={88} material="dark" label="Beats Studio">
      <g transform="translate(3 1)">
        <Body d="M11 50 C11 24 24.6 6 43 6 C61.4 6 75 24 75 50 L68.5 50 C68.5 28 58 13 43 13 C28 13 17.5 28 17.5 50 Z" />
        <SpecPath d="M24 14.8 C30 10.6 36.5 9 43 9 C49.5 9 56 10.6 62 14.8" strokeWidth={1.5} />
        <Body d={ellipse(26.5, 61, 5, 15)} />
        <Body d={ellipse(59.5, 61, 5, 15)} />
        <Body d={ellipse(16.5, 61, 12, 17)} />
        <Body d={ellipse(69.5, 61, 12, 17)} />
        <DetailCircle cx="16.5" cy="61" r="5.5" />
        <DetailCircle cx="69.5" cy="61" r="5.5" />
      </g>
    </Svg>
  );
}

/** Beats Solo: slimmer band with hinge seams and compact on-ear cups. */
function SoloOnEar() {
  return (
    <Svg w={92} h={88} material="dark" label="Beats Solo">
      <g transform="translate(3 1)">
        <Body d="M14 52 C14 26 26.4 8 43 8 C59.6 8 72 26 72 52 L66.6 52 C66.6 30 57 14 43 14 C29 14 19.4 30 19.4 52 Z" />
        <SpecPath d="M26 16 C31 12.2 37 10.6 43 10.6 C49 10.6 55 12.2 60 16" strokeWidth={1.4} />
        <DetailPath d="M17.2 38 H20.6 M65.4 38 H68.8" />
        <Body d={ellipse(25.4, 63, 4.2, 12)} />
        <Body d={ellipse(60.6, 63, 4.2, 12)} />
        <Body d={ellipse(17, 63, 11, 13)} />
        <Body d={ellipse(69, 63, 11, 13)} />
        <DetailCircle cx="17" cy="63" r="4.6" />
        <DetailCircle cx="69" cy="63" r="4.6" />
      </g>
    </Svg>
  );
}

/** Beats Flex / BeatsX / Powerbeats wired: neckband cable, battery pods, tethered buds. */
function Neckband() {
  const band = "M22 48 C22 64 30.4 76 43 76 C55.6 76 64 64 64 48";
  const bud = (cx: number, flip: boolean) => (
    <g transform={flip ? `translate(${2 * cx} 0) scale(-1 1)` : undefined}>
      <Body d={ellipse(cx, 13, 7.6, 7)} />
      <Body d={ellipse(cx - 7.2, 11.6, 3.4, 4.4)} transform={`rotate(12 ${cx - 7.2} 11.6)`} />
      <MeshPath d={ellipse(cx - 7.6, 11.5, 1.3, 2.0)} transform={`rotate(12 ${cx - 7.6} 11.5)`} />
      <DetailCircle cx={cx} cy={13} r={3.4} />
    </g>
  );
  return (
    <Svg w={92} h={88} material="dark" label="Beats Earphones">
      <g transform="translate(3 1)">
        <path d={band} fill="none" stroke="var(--c-illo-dark-band-outer)" strokeWidth={6.5} strokeLinecap="round" />
        <path d={band} fill="none" stroke="var(--c-illo-dark-band-inner)" strokeWidth={3.5} strokeLinecap="round" />
        <DetailPath d="M22 30 V20 M64 30 V20" />
        <Body d={rrect(17.5, 29, 9, 21, 4.5)} />
        <Body d={rrect(59.5, 29, 9, 21, 4.5)} />
        <DetailPath d="M22 35 V39" />
        {bud(22, true)}
        {bud(64, false)}
      </g>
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

  if (part === "case" || part === "single") {
    return <Case {...CASES[family]} led={led} />;
  }

  const mirror = part === "right";
  switch (family) {
    case "airpods":
      return <ClassicBud mirror={mirror} />;
    case "airpods_open":
      return <OpenBud mirror={mirror} />;
    case "airpods_pro":
      return <ProBud mirror={mirror} />;
    case "beats_fit":
      return <FitBud mirror={mirror} />;
    case "beats_buds":
      return <StemlessBud mirror={mirror} />;
    case "powerbeats_pro":
      return <HookBud mirror={mirror} />;
  }
}
