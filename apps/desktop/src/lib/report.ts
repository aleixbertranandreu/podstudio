import pkg from "../../package.json";
import { BTDevice, StateSnapshot } from "../types/podstudio";

export const TRANSPORT: Record<StateSnapshot["driver_status"], string> = {
  native_linux_l2cap: "AAP / L2CAP 0x1001",
  windows_kmdf_active: "AAP / KMDF L2CAP 0x1001",
  windows_ble_only: "Bluetooth LE",
  unavailable: "—",
};

/** Handshake, battery, ears, settings, notifications, speech, features. */
const REPORT_OPCODES = new Set(["01", "04", "06", "09", "0f", "4b", "4d"]);

/** Takes out whatever says whose they are. */
function anonymous(text: string, { aap, device }: StateSnapshot) {
  const secret = [device?.mac, aap.serial, device?.name, aap.device_name].filter(Boolean) as string[];
  // Many people leave the name of the model, which says nothing about them.
  return secret
    .filter((s) => !device?.model_name.includes(s))
    .reduce((out, s) => out.split(s).join("[hidden]"), text);
}

function summary({ aap, audio, device, driver_status, platform }: StateSnapshot) {
  return [
    `PodStudio ${pkg.version} · ${platform} · ${TRANSPORT[driver_status]}`,
    `Model: ${device?.model_name ?? "none"} (${device?.product_id ?? "—"})`,
    `Firmware: ${aap.firmware || "—"}`,
    `Connected: ${device?.connected ?? false} · controls: ${aap.aap_connected}`,
    `Profile: ${audio.active_profile || "—"}`,
    `Last error: ${aap.last_error || "none"}`,
  ];
}

/** For bug reports. Leaves out the address, the serial number and names. */
export function buildReport(snapshot: StateSnapshot) {
  // Other packets can carry the name, serial number or pairing keys.
  const packets = snapshot.packet_log.filter((line) => REPORT_OPCODES.has(line.split(" ")[5]));
  return anonymous([...summary(snapshot), "", ...packets].join("\n"), snapshot);
}

/** What the form about a model starts with: the same without packets, which don't fit. */
export function deviceReport(snapshot: StateSnapshot) {
  const { aap, device } = snapshot;
  return {
    device: [device?.model_name, aap.firmware].filter(Boolean).join(", "),
    report: anonymous(summary(snapshot).join("\n"), snapshot),
  };
}

/* ── Asking how it goes ──────────────────────────────── */

/** AirPods Pro 3: the ones it's made with. */
const TRIED = "0x2027";
const DAYS = 3 * 24 * 60 * 60 * 1000;
const key = (d: BTDevice) => `asked-${d.product_id}`;

/** Whether to ask, once per model: when it isn't one we have, after some days with it. */
export function asksHowItGoes({ aap, device }: StateSnapshot, now = Date.now()) {
  if (!device?.connected || !aap.aap_connected || device.product_id.toLowerCase() === TRIED) return false;
  const since = localStorage.getItem(key(device));
  if (!since) localStorage.setItem(key(device), String(now));
  return Boolean(since) && since !== "done" && now - Number(since) > DAYS;
}

export function askedHowItGoes(device: BTDevice) {
  localStorage.setItem(key(device), "done");
}
