import React from "react";
import ReactDOM from "react-dom/client";
import { MotionConfig } from "framer-motion";
import { IS_TAURI, usePodStudio } from "./hooks/usePodStudio";
import { proximityFromSnapshot, useAppearance } from "./hooks/useWindowChrome";
import { OpenLidPopup } from "./OpenLidPopup";
import "./styles/index.css";

function PopupRoot() {
  const { snapshot } = usePodStudio();
  useAppearance(snapshot.config.theme, snapshot.platform);
  return (
    <MotionConfig reducedMotion="user">
      <div className="fixed inset-0 flex items-end justify-center pb-10">
        {/* In the app, the pop-up waits for a real event; the browser demo uses demo data. */}
        <OpenLidPopup
          initial={IS_TAURI ? null : proximityFromSnapshot(snapshot)}
          canConnect={snapshot.features.connect}
        />
      </div>
    </MotionConfig>
  );
}

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <PopupRoot />
  </React.StrictMode>,
);
