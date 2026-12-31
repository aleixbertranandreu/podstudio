import { StateSnapshot } from "../types/podstudio";
import { deviceReport } from "./report";
import { IS_TAURI } from "../hooks/usePodStudio";

async function call(command: string, args?: Record<string, unknown>) {
  if (!IS_TAURI) return;
  const { invoke } = await import("@tauri-apps/api/core");
  await invoke(command, args).catch(() => {});
}

export const openBluetoothSettings = () => call("open_bluetooth_settings");
export const openProjectPage = (page: "home" | "issues" | "latest") => call("open_project_page", { page });
/** The form about a model, already with what it can know. Nothing is sent until they do. */
export const openDeviceForm = (snapshot: StateSnapshot) => call("open_device_form", deviceReport(snapshot));
