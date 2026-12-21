import { motion } from "framer-motion";
import { X } from "lucide-react";
import { useEffect, useState } from "react";
import { artFamily } from "./components/DeviceArt";
import { Hero } from "./components/Hero";
import { Button, IconButton } from "./components/ui";
import { IS_TAURI } from "./hooks/usePodStudio";
import { errorText, t } from "./lib/i18n";
import { BleProximityEvent, CommandResult } from "./types/podstudio";

/**
 * Pop-up shown when a nearby case is opened.
 * In the app it renders nothing until a real proximity event arrives;
 * `initial` is only used for the in-app preview and the browser demo.
 */
export function OpenLidPopup({
  initial = null,
  canConnect = true,
  onClose,
}: {
  initial?: BleProximityEvent | null;
  canConnect?: boolean;
  onClose?: () => void;
}) {
  const [event, setEvent] = useState<BleProximityEvent | null>(initial);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [hover, setHover] = useState(false);

  useEffect(() => {
    if (!IS_TAURI || onClose) return;
    let unlisten: (() => void) | undefined;
    (async () => {
      const { listen } = await import("@tauri-apps/api/event");
      unlisten = await listen<BleProximityEvent>("podstudio://open-lid", (ev) => {
        setError("");
        setEvent(ev.payload);
      });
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

  // It tells you and leaves, unless you're using it.
  useEffect(() => {
    if (!IS_TAURI || !event || hover || busy) return;
    const timer = window.setTimeout(close, event.connected ? 5000 : 12000);
    return () => window.clearTimeout(timer);
  }, [event, hover, busy, error]);

  const connect = async () => {
    if (IS_TAURI && event) {
      setBusy(true);
      setError("");
      const { invoke } = await import("@tauri-apps/api/core");
      const res = await invoke<CommandResult>("dispatch_command", {
        cmd: { action: "connect", mac: event.address },
      }).catch((): CommandResult => ({ ok: false }));
      setBusy(false);
      if (!res.ok) return setError(errorText(res.code));
    }
    close();
  };

  if (!event) return null;

  return (
    <motion.div
      key={event.timestamp}
      onMouseEnter={() => setHover(true)}
      onMouseLeave={() => setHover(false)}
      initial={{ opacity: 0, y: 8 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.2, ease: [0.2, 0, 0, 1] }}
      className="shell relative flex w-[300px] flex-col gap-5 px-5 pb-5 pt-4"
    >
      <div className="flex items-start justify-between gap-2">
        <div className="min-w-0">
          <h1 className="m-0 truncate text-title font-semibold text-fg">{event.model_name}</h1>
          <p className="m-0 text-small text-fg-2">{event.connected ? t.connected : t.nearby}</p>
        </div>
        <IconButton label={t.close} onClick={close} className="-mr-2 -mt-0.5">
          <X size={16} />
        </IconButton>
      </div>
      <Hero
        family={artFamily(event.product_id, event.asset_key)}
        live
        pieces={[
          { part: "left", label: t.left, info: event.left },
          { part: "case", label: t.case, info: event.case_bat },
          { part: "right", label: t.right, info: event.right },
        ]}
      />
      {error && (
        <p role="alert" className="-mb-2 mt-0 text-center text-small text-bad">
          {error}
        </p>
      )}
      {canConnect && !event.connected && (
        <Button variant="primary" size="lg" disabled={busy} onClick={connect}>
          {busy ? t.connecting : t.connect}
        </Button>
      )}
    </motion.div>
  );
}
