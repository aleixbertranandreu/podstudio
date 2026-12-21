import { AnimatePresence, MotionConfig, motion } from "framer-motion";
import { useCallback, useEffect, useRef, useState } from "react";
import { IS_TAURI, usePodStudio } from "./hooks/usePodStudio";
import { proximityFromSnapshot, useAppearance, useFitWindow } from "./hooks/useWindowChrome";
import { OpenLidPopup } from "./OpenLidPopup";
import type { CommandResult } from "./types/podstudio";
import { MainView } from "./views/Main";
import {
  DiagnosticsPage,
  EqPage,
  LicensePage,
  PressHoldPage,
  SettingsPage,
  SettingsRoot,
} from "./views/Settings";

type Page = "main" | SettingsPage;
const PAGES: Page[] = ["main", "settings", "press", "eq", "license", "diagnostics"];

const depth = (p: Page) => (p === "main" ? 0 : p === "settings" ? 1 : 2);
const parent = (p: Page): Page => (p === "main" || p === "settings" ? "main" : "settings");

const slide = {
  enter: (dir: number) => ({ x: dir * 24, opacity: 0 }),
  center: { x: 0, opacity: 1 },
  exit: (dir: number) => ({ x: dir * -24, opacity: 0 }),
};

async function hideWindow() {
  if (!IS_TAURI) return;
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  await getCurrentWindow().hide();
}

export function App() {
  const { snapshot, micTest, notice, dispatch, runMicTest } = usePodStudio();
  useAppearance(snapshot.config.theme, snapshot.platform);

  const [page, setPage] = useState<Page>(() => {
    const view = new URLSearchParams(window.location.search).get("view");
    return PAGES.includes(view as Page) ? (view as Page) : "main";
  });
  const [dir, setDir] = useState(1);
  const [preview, setPreview] = useState(false);
  const [activation, setActivation] = useState<CommandResult | null>(null);
  const shellRef = useRef<HTMLDivElement>(null);
  useFitWindow(shellRef);

  const go = useCallback(
    (to: Page) => {
      setDir(depth(to) >= depth(page) ? 1 : -1);
      setPage(to);
      if (to !== "license") setActivation(null);
    },
    [page]
  );
  const back = useCallback(() => go(parent(page)), [go, page]);

  const previewPopup = useCallback(async () => {
    const payload = proximityFromSnapshot(snapshot);
    if (!payload) return;
    if (!IS_TAURI) return setPreview(true);
    const [{ emitTo }, { invoke }] = await Promise.all([
      import("@tauri-apps/api/event"),
      import("@tauri-apps/api/core"),
    ]);
    await emitTo("popup", "podstudio://open-lid", payload);
    await invoke("show_open_lid_popup");
  }, [snapshot]);

  // "Open in PodStudio" from the thanks page or license email.
  useEffect(() => {
    if (!IS_TAURI) return;
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    import("@tauri-apps/api/event").then(({ listen }) =>
      listen<CommandResult>("podstudio://activation", ({ payload }) => {
        setActivation({ ok: payload.ok, message: payload.message, error: payload.error });
        setDir(1);
        setPage("license");
      }).then((fn) => (cancelled ? fn() : (unlisten = fn)))
    );
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      if (preview) setPreview(false);
      else if (page !== "main") back();
      else hideWindow();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [page, back, preview]);

  const pageProps = { snapshot, dispatch, go, back, onPreviewPopup: previewPopup, activation };

  return (
    <MotionConfig reducedMotion="user">
      <div className={IS_TAURI ? "" : "flex min-h-full items-start justify-center p-6"}>
        <div ref={shellRef} className="shell relative w-[360px] overflow-hidden">
          <AnimatePresence mode="popLayout" initial={false} custom={dir}>
            <motion.div
              key={page}
              custom={dir}
              variants={slide}
              initial="enter"
              animate="center"
              exit="exit"
              transition={{ duration: 0.2, ease: [0.2, 0, 0, 1] }}
            >
              {page === "main" && (
                <MainView
                  snapshot={snapshot}
                  micTest={micTest}
                  notice={notice}
                  dispatch={dispatch}
                  runMicTest={runMicTest}
                  onOpenSettings={() => go("settings")}
                />
              )}
              {page === "settings" && <SettingsRoot {...pageProps} />}
              {page === "press" && <PressHoldPage {...pageProps} />}
              {page === "eq" && <EqPage {...pageProps} />}
              {page === "license" && <LicensePage {...pageProps} />}
              {page === "diagnostics" && <DiagnosticsPage {...pageProps} />}
            </motion.div>
          </AnimatePresence>
        </div>
      </div>

      <AnimatePresence>
        {preview && (
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            className="fixed inset-0 z-50 grid place-items-center bg-black/40"
            onPointerDown={(e) => e.target === e.currentTarget && setPreview(false)}
          >
            <OpenLidPopup initial={proximityFromSnapshot(snapshot)} onClose={() => setPreview(false)} />
          </motion.div>
        )}
      </AnimatePresence>
    </MotionConfig>
  );
}
