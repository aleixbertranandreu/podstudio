import { motion } from "framer-motion";
import { X, Zap } from "lucide-react";
import { useEffect, useState } from "react";
import { IS_TAURI } from "./hooks/usePodStudio";
import { BleProximityEvent } from "./types/podstudio";

interface OpenLidPopupProps {
  embedded?: boolean;
  overrideTheme?: "dark" | "light";
  onClose?: () => void;
}

const DEFAULT_BLE: BleProximityEvent = {
  address: "AA:BB:CC:DD:EE:03",
  product_id: 0x2027,
  model_name: "AirPods Pro 3",
  asset_key: "airpods_pro",
  form_factor: "in_ear_pro",
  rssi: -46,
  left: { level: 94, status: 2, charging: false, available: true },
  right: { level: 96, status: 2, charging: false, available: true },
  case_bat: { level: 82, status: 1, charging: true, available: true },
  lid_open: true,
  lid_counter: 3,
  left_in_ear: false,
  right_in_ear: false,
  is_pairing_mode: false,
  timestamp: Date.now() / 1000,
};

function RingStat({
  label,
  pct,
  charging,
}: {
  label: string;
  pct: number | null;
  charging: boolean;
}) {
  const val = pct ?? 0;
  const r = 16;
  const circ = 2 * Math.PI * r;
  const strokeDashoffset = circ * (1 - val / 100);
  const ringColor = charging
    ? "#30D158"
    : val <= 20
      ? "#FF453A"
      : "#30D158";

  return (
    <div className="flex flex-col items-center gap-1">
      <div className="relative flex h-10 w-10 items-center justify-center">
        <svg width="40" height="40" className="-rotate-90">
          <circle
            cx="20"
            cy="20"
            r={r}
            fill="none"
            stroke="var(--vol-track)"
            strokeWidth="3.2"
          />
          {pct !== null && (
            <motion.circle
              cx="20"
              cy="20"
              r={r}
              fill="none"
              stroke={ringColor}
              strokeWidth="3.2"
              strokeLinecap="round"
              strokeDasharray={circ}
              initial={{ strokeDashoffset: circ }}
              animate={{ strokeDashoffset }}
              transition={{ type: "spring", stiffness: 180, damping: 24 }}
            />
          )}
        </svg>
        <span className="absolute text-[9.5px] font-semibold">
          {pct !== null ? `${pct}%` : "—"}
        </span>
      </div>
      <span className="flex items-center gap-0.5 text-[10px]" style={{ color: "var(--text-secondary)" }}>
        {label}
        {charging && <Zap size={9} className="fill-current text-[#30D158]" />}
      </span>
    </div>
  );
}

export function OpenLidPopup({ embedded, overrideTheme, onClose }: OpenLidPopupProps) {
  const [event, setEvent] = useState<BleProximityEvent>(DEFAULT_BLE);
  const theme = overrideTheme || "dark";

  useEffect(() => {
    if (!IS_TAURI || embedded) return;
    let unlisten: (() => void) | undefined;
    (async () => {
      const { listen } = await import("@tauri-apps/api/event");
      unlisten = await listen<BleProximityEvent>("podstudio://open-lid", (ev) => {
        setEvent(ev.payload);
      });
    })();
    return () => unlisten?.();
  }, [embedded]);

  const handleClose = async () => {
    if (onClose) {
      onClose();
      return;
    }
    if (IS_TAURI) {
      const { getCurrentWindow } = await import("@tauri-apps/api/window");
      await getCurrentWindow().hide();
    }
  };

  const handleConnect = async () => {
    if (IS_TAURI) {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("dispatch_command", { cmd: { action: "connect", mac: null } });
    }
    handleClose();
  };

  const singleAsset =
    event.asset_key === "airpods_max"
      ? "/assets/airpods_max.svg"
      : event.asset_key === "beats_overear"
        ? "/assets/beats_overear.svg"
        : null;
  const triadAssets =
    event.asset_key === "airpods_open"
      ? [
          "/assets/airpods_open_left.svg",
          "/assets/airpods_open_case.svg",
          "/assets/airpods_open_right.svg",
        ]
      : event.asset_key === "beats_inear"
        ? [
            "/assets/beats_inear_left.svg",
            "/assets/beats_inear_case.svg",
            "/assets/beats_inear_right.svg",
          ]
        : [
            "/assets/airpods_pro_left.png",
            "/assets/airpods_pro_case.png",
            "/assets/airpods_pro_right.png",
          ];

  return (
    <div className={theme === "light" ? "theme-light" : "theme-dark"}>
      <motion.div
        initial={{ opacity: 0, y: 24, scale: 0.94 }}
        animate={{ opacity: 1, y: 0, scale: 1 }}
        exit={{ opacity: 0, y: 18, scale: 0.95 }}
        transition={{ type: "spring", stiffness: 360, damping: 28 }}
        className="popover-shell relative flex w-[288px] flex-col items-center gap-3 p-4 text-center shadow-2xl"
      >
        {!embedded && (
          <button
            type="button"
            onClick={handleClose}
            className="absolute right-3 top-3 flex h-6 w-6 cursor-pointer items-center justify-center rounded-full border-0"
            style={{ background: "var(--pill-bg)", color: "var(--text-secondary)" }}
          >
            <X size={13} />
          </button>
        )}

        <div className="flex flex-col">
          <span className="text-[15px] font-semibold tracking-[-0.02em]">
            {event.model_name}
          </span>
          <span className="text-[10.5px]" style={{ color: "var(--text-secondary)" }}>
            Nearby · BLE Continuity 0x004C
          </span>
        </div>

        {/* Floating Apple iOS-style studio turntable stage */}
        <div className="relative flex h-[104px] w-full items-center justify-center">
          <div
            className="pointer-events-none absolute h-[74px] w-[160px] rounded-full blur-2xl"
            style={{ background: "rgba(10, 132, 255, 0.22)" }}
          />
          <motion.div
            animate={{ y: [-2, 3, -2], rotateY: [-8, 8, -8] }}
            transition={{ duration: 4.5, repeat: Infinity, ease: "easeInOut" }}
            className="relative flex items-center gap-2"
          >
            {singleAsset ? (
              <img
                src={singleAsset}
                alt={event.model_name}
                className="h-[88px] w-auto object-contain drop-shadow-lg"
              />
            ) : (
              <>
                <img
                  src={triadAssets[0]}
                  alt="Left"
                  className="h-[74px] w-auto object-contain drop-shadow-lg"
                />
                <img
                  src={triadAssets[1]}
                  alt="Case"
                  className="h-[64px] w-auto object-contain drop-shadow-lg"
                />
                <img
                  src={triadAssets[2]}
                  alt="Right"
                  className="h-[74px] w-auto object-contain drop-shadow-lg"
                />
              </>
            )}
          </motion.div>
        </div>

        {/* Battery rings */}
        <div className="grid w-full grid-cols-3 gap-2">
          <RingStat label="Left" pct={event.left.level} charging={event.left.charging} />
          <RingStat label="Case" pct={event.case_bat.level} charging={event.case_bat.charging} />
          <RingStat label="Right" pct={event.right.level} charging={event.right.charging} />
        </div>

        <motion.button
          type="button"
          whileTap={{ scale: 0.96 }}
          onClick={handleConnect}
          className="mt-0.5 w-full cursor-pointer rounded-full border-0 py-2 text-[12.5px] font-semibold text-white"
          style={{
            background: "var(--accent)",
            boxShadow: "0 4px 14px rgba(10, 132, 255, 0.35)",
          }}
        >
          Connect
        </motion.button>
      </motion.div>
    </div>
  );
}
