import { IS_TAURI } from "../hooks/usePodStudio";

/** Pages on the license site. The native side owns the URLs. */
export type StorePage = "buy" | "recover";

const SITE = "https://podstudio-license.vercel.app";
const BROWSER_URLS: Record<StorePage, string> = { buy: `${SITE}/buy`, recover: `${SITE}/` };

export async function openStorePage(page: StorePage) {
  if (!IS_TAURI) {
    window.open(BROWSER_URLS[page], "_blank", "noopener");
    return;
  }
  const { invoke } = await import("@tauri-apps/api/core");
  await invoke("open_store_page", { page });
}
