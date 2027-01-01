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
    // What Windows draws behind has to match.
    if (IS_TAURI && platform === "windows") {
      import("@tauri-apps/api/core")
        .then(({ invoke }) => invoke<boolean>("set_dark", { dark: resolved === "dark" }))
        .then((rounds) => (el.dataset.frame = rounds ? "round" : "square"))
        .catch(() => {});
    }
  }, [resolved, platform]);

  useSystemAccent();
  return resolved;
}

/** Relative luminance (WCAG) of a #rrggbb colour. */
function luminance(hex: string) {
  const [r, g, b] = [1, 3, 5].map((i) => {
    const c = parseInt(hex.slice(i, i + 2), 16) / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/**
 * Uses the desktop's accent colour (GNOME, KDE, Windows) when it has one,
 * re-reading it whenever the window regains focus.
 */
function useSystemAccent() {
  useEffect(() => {
    if (!IS_TAURI) return;
    let alive = true;
    const apply = async () => {
      const { invoke } = await import("@tauri-apps/api/core");
      const accent = await invoke<string | null>("system_accent").catch(() => null);
      if (!alive) return;
      const root = document.documentElement.style;
      if (accent && /^#[0-9a-f]{6}$/i.test(accent)) {
        root.setProperty("--c-accent", accent);
        root.setProperty("--c-on-accent", luminance(accent) > 0.45 ? "#111113" : "#ffffff");
      } else {
        root.removeProperty("--c-accent");
        root.removeProperty("--c-on-accent");
      }
    };
    apply();
    window.addEventListener("focus", apply);
    return () => {
      alive = false;
      window.removeEventListener("focus", apply);
    };
  }, []);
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
        const { invoke } = await import("@tauri-apps/api/core");
        await invoke("fit_window", { width: w, height: h }).catch(() => {});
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
    connected: d.connected,
    timestamp: Date.now() / 1000,
  };
}
