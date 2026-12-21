import { motion } from "framer-motion";
import { X } from "lucide-react";
import { useEffect, useState } from "react";
import { artFamily } from "./components/DeviceArt";
import { Hero } from "./components/Hero";
import { Button, IconButton } from "./components/ui";
import { IS_TAURI } from "./hooks/usePodStudio";
import { BleProximityEvent } from "./types/podstudio";

/**
 * Pop-up shown when a nearby case is opened.
 * In the app it renders nothing until a real proximity event arrives;
 * `initial` is only used for the in-app preview and the browser demo.
 */
export function OpenLidPopup({
  initial = null,
  onClose,
}: {
  initial?: BleProximityEvent | null;
  onClose?: () => void;
}) {
  const [event, setEvent] = useState<BleProximityEvent | null>(initial);

  useEffect(() => {
    if (!IS_TAURI || onClose) return;
    let unlisten: (() => void) | undefined;
    (async () => {
      const { listen } = await import("@tauri-apps/api/event");
      unlisten = await listen<BleProximityEvent>("podstudio://open-lid", (ev) => setEvent(ev.payload));
    })();
    return () => unlisten?.();
  }, [onClose]);

  const close = async () => {
    if (onClose) return onClose();
    if (IS_TAURI) {
      const { getCurrentWindow } = await import("@tauri-apps/api/window");
      await getCurrentWindow().hide();
    }
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopImmediatePropagation();
        close();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  });

  const connect = async () => {
    if (IS_TAURI && event) {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("dispatch_command", { cmd: { action: "connect", mac: event.address } });
    }
    close();
  };

  if (!event) return null;

  return (
    <motion.div
      initial={{ opacity: 0, y: 8 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.2, ease: [0.2, 0, 0, 1] }}
      className="shell relative flex w-[300px] flex-col gap-5 px-5 pb-5 pt-4"
    >
      <div className="flex items-start justify-between gap-2">
        <div className="min-w-0">
          <h1 className="m-0 truncate text-title font-semibold text-fg">{event.model_name}</h1>
          <p className="m-0 text-small text-fg-2">Nearby</p>
        </div>
        <IconButton label="Close" onClick={close} className="-mr-2 -mt-0.5">
          <X size={16} />
        </IconButton>
      </div>
      <Hero
        family={artFamily(event.product_id, event.asset_key)}
        live
        mode={2}
        pieces={[
          { part: "left", label: "Left", info: event.left },
          { part: "case", label: "Case", info: event.case_bat },
          { part: "right", label: "Right", info: event.right },
        ]}
      />
      <Button variant="primary" className="h-9 w-full" onClick={connect}>
        Connect
      </Button>
    </motion.div>
  );
}
