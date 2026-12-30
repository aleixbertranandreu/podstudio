import { AnimatePresence, Variants, motion } from "framer-motion";
import { X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { artFamily } from "./components/DeviceArt";
import { Hero } from "./components/Hero";
import { Button, IconButton } from "./components/ui";
import { IS_TAURI } from "./hooks/usePodStudio";
import { errorText, t } from "./lib/i18n";
import { BleProximityEvent, CommandResult } from "./types/podstudio";

const CARD: Variants = {
  hidden: { opacity: 0, y: 64, scale: 0.95 },
  shown: {
    opacity: 1,
    y: 0,
    scale: 1,
    transition: { type: "spring", stiffness: 300, damping: 28, opacity: { duration: 0.18 } },
  },
  gone: { opacity: 0, y: 36, scale: 0.97, transition: { duration: 0.2, ease: [0.4, 0, 1, 1] } },
};

/**
 * Pop-up shown when a nearby case is opened.
 * In the app it renders nothing until a real proximity event arrives;
 * `initial` is only used for the in-app preview and the browser demo.
 *
 * Its window is transparent, bigger than the card and never moves or changes size:
 * everything you see move is the card inside it.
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
  const [ready, setReady] = useState(false);
  const card = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!IS_TAURI || onClose) return;
    let unlisten: (() => void) | undefined;
    (async () => {
      const { listen } = await import("@tauri-apps/api/event");
      unlisten = await listen<BleProximityEvent>("podstudio://open-lid", (ev) => {
        setError("");
        setEvent(ev.payload);
      });
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("window_ready").catch(() => {});
    })();
    return () => unlisten?.();
  }, [onClose]);

  // Plays the exit; the window goes away once it's over.
  const close = () => setEvent(null);
  const showing = useRef(false);
  showing.current = event !== null;

  // Decode the pictures and paint once before moving: doing both at once stutters.
  const present = event !== null;
  useEffect(() => {
    if (!present) {
      setReady(false);
      // Hidden under the pointer, the card never hears it leave.
      setHover(false);
      return;
    }
    let frame = 0;
    const start = () => {
      frame = requestAnimationFrame(() => {
        frame = requestAnimationFrame(() => setReady(true));
      });
    };
    const pictures = [...(card.current?.querySelectorAll("img") ?? [])];
    let left = false;
    Promise.allSettled(pictures.map((p) => p.decode())).then(() => left || start());
    return () => {
      left = true;
      cancelAnimationFrame(frame);
    };
  }, [present]);

  const gone = () => {
    if (onClose) return onClose();
    if (!IS_TAURI) return;
    // Two frames, so that what the window keeps is empty. Hidden windows don't repaint,
    // and an old card would flash the next time.
    requestAnimationFrame(() =>
      requestAnimationFrame(async () => {
        const { getCurrentWindow } = await import("@tauri-apps/api/window");
        if (!showing.current) await getCurrentWindow().hide();
      }),
    );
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

  return (
    <AnimatePresence onExitComplete={gone}>
      {event && (
        <motion.div
          key="card"
          ref={card}
          onMouseMove={() => setHover(true)}
          onMouseLeave={() => setHover(false)}
          variants={CARD}
          initial="hidden"
          animate={ready ? "shown" : "hidden"}
          exit="gone"
          className="shell popup-card relative flex w-[340px] flex-col gap-5 px-5 pb-5 pt-4"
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
            scale={1.22}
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
      )}
    </AnimatePresence>
  );
}
