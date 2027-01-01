import { AnimatePresence, MotionConfig, motion } from "framer-motion";
import { useCallback, useEffect, useRef, useState } from "react";
import { IS_TAURI, usePodStudio } from "./hooks/usePodStudio";
import { proximityFromSnapshot, useAppearance, useFitWindow } from "./hooks/useWindowChrome";
import { OpenLidPopup } from "./OpenLidPopup";
import { MainView } from "./views/Main";
import {
  AdvancedPage,
  DiagnosticsPage,
  EqPage,
  ExtrasPage,
  SpatialPage,
  MorePage,
  PressHoldPage,
  SettingsPage,
  SettingsRoot,
  SharingPage,
  TransparencyPage,
} from "./views/Settings";

type Page = "main" | SettingsPage;
/** Where "back" goes from each page. */
const PARENT: Record<Page, Page> = {
  main: "main",
  settings: "main",
  press: "settings",
  spatial: "settings",
  eq: "settings",
  sharing: "settings",
  more: "settings",
  extras: "more",
  transparency: "more",
  advanced: "more",
  diagnostics: "advanced",
};
const depth = (p: Page): number => (p === "main" ? 0 : 1 + depth(PARENT[p]));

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
    return view && view in PARENT ? (view as Page) : "main";
  });
  const [dir, setDir] = useState(1);
  const [preview, setPreview] = useState(false);
  const shellRef = useRef<HTMLDivElement>(null);
  useFitWindow(shellRef);

  const go = useCallback(
    (to: Page) => {
      setDir(depth(to) >= depth(page) ? 1 : -1);
      setPage(to);
    },
    [page]
  );
  const back = useCallback(() => go(PARENT[page]), [go, page]);

  const previewPopup = useCallback(async () => {
    const payload = proximityFromSnapshot(snapshot);
    if (!payload) return;
    if (!IS_TAURI) return setPreview(true);
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("show_open_lid_popup", { event: payload });
  }, [snapshot]);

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

  const pageProps = { snapshot, dispatch, go, back, notice, onPreviewPopup: previewPopup };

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
                  onOpenExtras={() => go("extras")}
                />
              )}
              {page === "settings" && <SettingsRoot {...pageProps} />}
              {page === "more" && <MorePage {...pageProps} />}
              {page === "extras" && <ExtrasPage {...pageProps} />}
              {page === "advanced" && <AdvancedPage {...pageProps} />}
              {page === "press" && <PressHoldPage {...pageProps} />}
              {page === "spatial" && <SpatialPage {...pageProps} />}
              {page === "eq" && <EqPage {...pageProps} />}
              {page === "transparency" && <TransparencyPage {...pageProps} />}
              {page === "sharing" && <SharingPage {...pageProps} />}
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
