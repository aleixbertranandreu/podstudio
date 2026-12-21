import React from "react";
import ReactDOM from "react-dom/client";
import { OpenLidPopup } from "./OpenLidPopup";
import "./styles/index.css";

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <div className="flex h-full w-full items-center justify-center p-2">
      <OpenLidPopup />
    </div>
  </React.StrictMode>
);
