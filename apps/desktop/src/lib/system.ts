import { IS_TAURI } from "../hooks/usePodStudio";

async function call(command: string, args?: Record<string, unknown>) {
  if (!IS_TAURI) return;
  const { invoke } = await import("@tauri-apps/api/core");
  await invoke(command, args).catch(() => {});
}

export const openBluetoothSettings = () => call("open_bluetooth_settings");
export const openProjectPage = (page: "home" | "issues") => call("open_project_page", { page });
