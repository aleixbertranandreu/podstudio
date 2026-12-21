import { motion } from "framer-motion";
import {
  AAPState,
  BTDevice,
  MODE_ADAPTIVE,
  MODE_ANC,
  MODE_TRANSPARENCY,
} from "../types/podstudio";

interface HeroStageProps {
  device: BTDevice | null;
  aap: AAPState;
  isLight: boolean;
}

const MODE_GLOW: Record<number, string> = {
  [MODE_ANC]: "rgba(10, 132, 255, 0.26)",
  [MODE_TRANSPARENCY]: "rgba(48, 209, 88, 0.24)",
  [MODE_ADAPTIVE]: "rgba(94, 92, 230, 0.28)",
};

const MODE_RING: Record<number, string> = {
  [MODE_ANC]: "#0A84FF",
  [MODE_TRANSPARENCY]: "#30D158",
  [MODE_ADAPTIVE]: "#5E5CE6",
};

function assetPaths(assetKey: string): {
  single?: string;
  left?: string;
  caseImg?: string;
  right?: string;
} {
  switch (assetKey) {
    case "airpods_open":
      return {
        left: "/assets/airpods_open_left.svg",
        caseImg: "/assets/airpods_open_case.svg",
        right: "/assets/airpods_open_right.svg",
      };
    case "airpods_max":
      return { single: "/assets/airpods_max.svg" };
    case "beats_inear":
      return {
        left: "/assets/beats_inear_left.svg",
        caseImg: "/assets/beats_inear_case.svg",
        right: "/assets/beats_inear_right.svg",
      };
    case "beats_overear":
      return { single: "/assets/beats_overear.svg" };
    case "airpods_pro":
    default:
      return {
        left: "/assets/airpods_pro_left.png",
        caseImg: "/assets/airpods_pro_case.png",
        right: "/assets/airpods_pro_right.png",
      };
  }
}

function WaveRings({ mode, color }: { mode: number | null; color: string }) {
  if (mode !== MODE_ANC && mode !== MODE_TRANSPARENCY && mode !== MODE_ADAPTIVE) {
    return null;
  }
  const inward = mode === MODE_ANC;
  return (
    <div className="pointer-events-none absolute inset-0 flex items-center justify-center">
      {[0, 1].map((idx) => (
        <motion.span
          key={`${mode}-${idx}`}
          className="absolute rounded-full"
          style={{
            width: 58,
            height: 58,
            border: `1.25px solid ${color}`,
          }}
          initial={{ scale: inward ? 1.45 : 0.72, opacity: 0 }}
          animate={{
            scale: inward ? [1.45, 0.78] : [0.72, 1.48],
            opacity: [0, 0.34, 0],
          }}
          transition={{
            duration: 2.6,
            repeat: Infinity,
            delay: idx * 1.3,
            ease: "easeInOut",
          }}
        />
      ))}
    </div>
  );
}

export function HeroStage({ device, aap, isLight }: HeroStageProps) {
  const connected = Boolean(device?.connected);
  const assetKey = device?.asset_key || "airpods_pro";
  const paths = assetPaths(assetKey);
  const glow =
    connected && aap.listening_mode && MODE_GLOW[aap.listening_mode]
      ? MODE_GLOW[aap.listening_mode]
      : "rgba(142, 142, 147, 0.14)";
  const ringColor =
    (aap.listening_mode && MODE_RING[aap.listening_mode]) || "#0A84FF";

  const studioDrop = isLight
    ? "drop-shadow(0 8px 12px rgba(0, 0, 0, 0.16))"
    : "drop-shadow(0 8px 14px rgba(0, 0, 0, 0.42))";

  return (
    <div className="relative flex h-[92px] w-full items-center justify-center overflow-visible">
      {/* Smooth ambient Apple Control Center aura */}
      <motion.div
        className="pointer-events-none absolute h-[64px] w-[220px] rounded-full blur-2xl"
        animate={{ backgroundColor: glow, opacity: connected ? (isLight ? 0.44 : 0.62) : 0.14 }}
        transition={{ duration: 0.55, ease: "easeOut" }}
      />

      {paths.single ? (
        <div className="relative flex items-center justify-center">
          {connected && <WaveRings mode={aap.listening_mode} color={ringColor} />}
          <motion.img
            src={paths.single}
            alt={device?.model_name || "Headphones"}
            className="relative h-[82px] w-auto object-contain"
            style={{ filter: studioDrop }}
            animate={{
              y: connected ? [0, -2.5, 0] : 0,
              opacity: connected ? 1 : 0.46,
            }}
            transition={{
              y: { duration: 4.2, repeat: Infinity, ease: "easeInOut" },
              opacity: { duration: 0.3 },
            }}
          />
        </div>
      ) : (
        <div className="relative grid w-full grid-cols-3 items-center px-2">
          {/* Left Bud */}
          <div className="relative flex items-center justify-center">
            {connected && <WaveRings mode={aap.listening_mode} color={ringColor} />}
            <motion.img
              src={paths.left}
              alt="Left Earbud"
              className="relative h-[70px] w-auto object-contain"
              style={{ filter: studioDrop }}
              animate={{
                y: connected ? [-1.5, 1.8, -1.5] : 0,
                opacity: connected ? 1 : 0.44,
              }}
              transition={{
                y: { duration: 3.8, repeat: Infinity, ease: "easeInOut" },
                opacity: { duration: 0.3 },
              }}
            />
          </div>

          {/* Charging Case */}
          <div className="relative flex items-center justify-center">
            <motion.img
              src={paths.caseImg}
              alt="Charging Case"
              className="relative h-[58px] w-auto object-contain"
              style={{ filter: studioDrop }}
              animate={{
                opacity: connected
                  ? aap.case.available
                    ? 0.98
                    : isLight
                      ? 0.62
                      : 0.50
                  : 0.38,
                scale: aap.case.available ? 1 : 0.96,
              }}
              transition={{ duration: 0.35 }}
            />
          </div>

          {/* Right Bud */}
          <div className="relative flex items-center justify-center">
            {connected && <WaveRings mode={aap.listening_mode} color={ringColor} />}
            <motion.img
              src={paths.right}
              alt="Right Earbud"
              className="relative h-[70px] w-auto object-contain"
              style={{ filter: studioDrop }}
              animate={{
                y: connected ? [1.6, -1.6, 1.6] : 0,
                opacity: connected ? 1 : 0.44,
              }}
              transition={{
                y: { duration: 3.8, repeat: Infinity, ease: "easeInOut" },
                opacity: { duration: 0.3 },
              }}
            />
          </div>
        </div>
      )}
    </div>
  );
}
