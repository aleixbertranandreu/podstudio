import { useEffect, useState } from "react";
import pkg from "../../package.json";
import { IS_TAURI } from "../hooks/usePodStudio";

const LATEST = "https://api.github.com/repos/aleixbertranandreu/podstudio/releases/latest";
const DAY = 24 * 60 * 60 * 1000;
const KEY = "update";

interface Known {
  /** When GitHub was last asked. */
  at: number;
  version: string;
  /** The version whose notice was closed. */
  closed?: string;
}

function read(): Known {
  try {
    const known = JSON.parse(localStorage.getItem(KEY) ?? "");
    if (typeof known.at === "number" && typeof known.version === "string") return known;
  } catch {
    // Nothing kept yet.
  }
  return { at: 0, version: "" };
}

/** Whether version `a` comes after `b`. Anything that isn't a version doesn't. */
export function isNewer(a: string, b: string) {
  const parts = (v: string) => /^v?(\d+)\.(\d+)\.(\d+)$/.exec(v)?.slice(1).map(Number);
  const [x, y] = [parts(a), parts(b)];
  if (!x || !y) return false;
  const i = x.findIndex((n, k) => n !== y[k]);
  return i >= 0 && x[i] > y[i];
}

/** Asks GitHub, at most once a day. Only the version comes back; nothing is told. */
export async function latestVersion(now = Date.now()): Promise<string> {
  const known = read();
  if (now >= known.at && now - known.at < DAY) return known.version;
  let version = known.version;
  try {
    const reply = await fetch(LATEST, { headers: { Accept: "application/vnd.github+json" } });
    if (reply.ok) version = String((await reply.json()).tag_name).replace(/^v/, "");
  } catch {
    // Offline: another day.
  }
  localStorage.setItem(KEY, JSON.stringify({ ...read(), at: now, version }));
  return version;
}

/** The new version, if there's one, and how to stop hearing about it. */
export function useUpdate(enabled: boolean): { version: string | null; close: () => void } {
  const [version, setVersion] = useState<string | null>(() =>
    IS_TAURI ? null : new URLSearchParams(window.location.search).get("update")
  );
  const [closed, setClosed] = useState(() => read().closed);
  useEffect(() => {
    if (!IS_TAURI || !enabled) return;
    let here = true;
    const look = () =>
      latestVersion().then((v) => here && setVersion(isNewer(v, pkg.version) ? v : null));
    look();
    window.addEventListener("focus", look);
    return () => {
      here = false;
      window.removeEventListener("focus", look);
    };
  }, [enabled]);
  return {
    version: enabled && version !== closed ? version : null,
    close: () => {
      if (!version) return;
      localStorage.setItem(KEY, JSON.stringify({ ...read(), closed: version }));
      setClosed(version);
    },
  };
}
