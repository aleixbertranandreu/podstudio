import React, { useRef } from "react";
import ReactDOM from "react-dom/client";
import { MotionConfig } from "framer-motion";
import { IS_TAURI, usePodStudio } from "./hooks/usePodStudio";
import { proximityFromSnapshot, useAppearance, useFitWindow } from "./hooks/useWindowChrome";
import { OpenLidPopup } from "./OpenLidPopup";
import "./styles/index.css";

function PopupRoot() {
  const { snapshot } = usePodStudio();
  useAppearance(snapshot.config.theme, snapshot.platform);
  const ref = useRef<HTMLDivElement>(null);
  useFitWindow(ref);
  return (
    <MotionConfig reducedMotion="user">
      <div className={IS_TAURI ? "" : "flex min-h-full items-start justify-center p-6"}>
        <div ref={ref} className="w-fit">
          {/* In the app, the pop-up waits for a real event; the browser demo uses demo data. */}
          <OpenLidPopup
            initial={IS_TAURI ? null : proximityFromSnapshot(snapshot)}
            canConnect={snapshot.features.connect}
          />
        </div>
      </div>
    </MotionConfig>
  );
}

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <PopupRoot />
  </React.StrictMode>
);
