/**
 * Pictures of the 10 supported AirPods and Beats families.
 *
 * They're renders of our own 3D models: see `art/` at the root of the repository.
 * Don't replace them with product photos, which belong to Apple.
 */
import { cx } from "./ui";

const IMAGES = import.meta.glob<string>("../assets/devices/*.webp", {
  eager: true,
  import: "default",
  query: "?url",
});
const image = (name: string) => IMAGES[`../assets/devices/${name}.webp`];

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
  0x2036: "airpods_open",
  0x2030: "airpods_open",
  0x200e: "airpods_pro",
  0x2014: "airpods_pro",
  0x2024: "airpods_pro",
  0x2027: "airpods_pro",
  0x200a: "airpods_max",
  0x201f: "airpods_max",
  0x202d: "airpods_max",
  0x2012: "beats_fit",
  0x202f: "beats_fit",
  0x2011: "beats_buds",
  0x2016: "beats_buds",
  0x2026: "beats_buds",
  0x200b: "powerbeats_pro",
  0x2028: "powerbeats_pro",
  0x201d: "powerbeats_pro",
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

/* ── Sizes, in display pixels ─────────────────────────── */

type Paired = Exclude<ArtFamily, "airpods_max" | "beats_studio" | "beats_solo" | "beats_wired">;

/** Heights, and how far down the case its light is. */
const SIZES: Record<Paired, { bud: number; case: number; light: string }> = {
  airpods: { bud: 74, case: 66, light: "46.5%" },
  airpods_open: { bud: 70, case: 58, light: "51%" },
  airpods_pro: { bud: 72, case: 58, light: "53.5%" },
  beats_fit: { bud: 60, case: 58, light: "51.5%" },
  beats_buds: { bud: 54, case: 48, light: "53.5%" },
  powerbeats_pro: { bud: 70, case: 58, light: "58.5%" },
};

const SINGLE_HEIGHT = 92;

/* ── Public API ───────────────────────────────────────── */

/** Decorative: the label and battery next to it say the same in text. */
export function DeviceArt({
  family,
  part,
  led,
  scale = 1,
}: {
  family: ArtFamily;
  part: Part;
  led?: boolean;
  scale?: number;
}) {
  if (isSingle(family)) {
    return (
      <img
        src={image(`${family}-single`)}
        alt=""
        style={{ height: SINGLE_HEIGHT * scale }}
        className="illo-drop max-w-none"
        draggable={false}
      />
    );
  }
  const size = SIZES[family as Paired];
  if (part === "case" || part === "single") {
    return (
      <span className="relative block illo-drop">
        <img src={image(`${family}-case`)} alt="" style={{ height: size.case * scale }} className="max-w-none" draggable={false} />
        {led && (
          <span
            className="absolute left-1/2 h-[3px] w-[3px] -translate-x-1/2 -translate-y-1/2 rounded-full bg-[#30d158]"
            style={{ top: size.light }}
          />
        )}
      </span>
    );
  }
  return (
    <img
      src={image(`${family}-bud`)}
      alt=""
      style={{ height: size.bud * scale }}
      className={cx("illo-drop max-w-none", part === "right" && "-scale-x-100")}
      draggable={false}
    />
  );
}
