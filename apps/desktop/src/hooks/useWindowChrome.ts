import { RefObject, useEffect, useLayoutEffect, useState } from "react";
import { BleProximityEvent, StateSnapshot } from "../types/podstudio";
import { IS_TAURI } from "./usePodStudio";

/**
 * Resolves the theme preference, and applies theme + platform to <html> so
 * every surface (menus, overlays, the pop-up window) reads the same tokens.
 */
export function useAppearance(pref: "dark" | "light" | "auto", platform: string): "dark" | "light" {
  const [systemLight, setSystemLight] = useState(
    () => window.matchMedia("(prefers-color-scheme: light)").matches
  );
  useEffect(() => {
    const mq = window.matchMedia("(prefers-color-scheme: light)");
    const on = (e: MediaQueryListEvent) => setSystemLight(e.matches);
    mq.addEventListener("change", on);
    return () => mq.removeEventListener("change", on);
  }, []);

  const resolved = pref === "auto" ? (systemLight ? "light" : "dark") : pref;

  // Layout effect: the theme must be on <html> before the first paint, or colour
  // transitions animate from the browser defaults.
  useLayoutEffect(() => {
    const el = document.documentElement;
    el.classList.toggle("theme-dark", resolved === "dark");
    el.classList.toggle("theme-light", resolved === "light");
    el.dataset.platform = platform === "windows" ? "windows" : "linux";
  }, [resolved, platform]);

  return resolved;
}

/** Keeps the (undecorated, transparent) Tauri window exactly the size of its content. */
export function useFitWindow(ref: RefObject<HTMLElement | null>) {
  useEffect(() => {
    const el = ref.current;
    if (!IS_TAURI || !el) return;
    let frame = 0;
    let last = "";
    const ro = new ResizeObserver(() => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(async () => {
        const w = Math.ceil(el.offsetWidth);
        const h = Math.ceil(el.offsetHeight);
        const key = `${w}x${h}`;
        if (key === last || w === 0 || h === 0) return;
        last = key;
        const [{ getCurrentWindow }, { LogicalSize }] = await Promise.all([
          import("@tauri-apps/api/window"),
          import("@tauri-apps/api/dpi"),
        ]);
        await getCurrentWindow().setSize(new LogicalSize(w, h));
      });
    });
    ro.observe(el);
    return () => {
      ro.disconnect();
      cancelAnimationFrame(frame);
    };
  }, [ref]);
}

/** The open-lid pop-up payload for the current device (used by "Preview"). */
export function proximityFromSnapshot(s: StateSnapshot): BleProximityEvent | null {
  const d = s.device;
  if (!d) return null;
  return {
    address: d.mac,
    product_id: parseInt(d.product_id, 16) || 0,
    model_name: d.model_name,
    asset_key: d.asset_key,
    form_factor: d.form_factor,
    rssi: 0,
    left: s.aap.left,
    right: s.aap.right,
    case_bat: s.aap.case,
    lid_open: true,
    lid_counter: 0,
    left_in_ear: false,
    right_in_ear: false,
    is_pairing_mode: false,
    timestamp: Date.now() / 1000,
  };
}
