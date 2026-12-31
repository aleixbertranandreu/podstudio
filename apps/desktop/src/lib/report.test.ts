import { expect, test } from "vitest";
import { makeDemoSnapshot } from "../hooks/usePodStudio";
import { askedHowItGoes, asksHowItGoes, buildReport, deviceReport } from "./report";

function mine(name: string) {
  const s = makeDemoSnapshot("dark", "airpods_open");
  s.device = { ...s.device!, name, mac: "AA:BB:CC:11:22:33" };
  s.aap = { ...s.aap, aap_connected: true, serial: "H9XK1234", device_name: name, firmware: "7B21" };
  s.packet_log = [
    "10:00:00 < 04 00 04 00 04 00 03".replace("04 00 04 00 04", "a b c 04"),
    `10:00:01 < x y z 1d ${name} H9XK1234`,
    `10:00:02 < x y z 04 ${name}`,
  ];
  return s;
}

test("reports leave out whose they are", () => {
  const s = mine("Aina's AirPods");
  for (const text of [buildReport(s), JSON.stringify(deviceReport(s))]) {
    expect(text).toContain("AirPods 4");
    expect(text).toContain("7B21");
    for (const secret of ["Aina", "AA:BB:CC:11:22:33", "H9XK1234"]) expect(text).not.toContain(secret);
  }
  expect(deviceReport(s).device).toBe("AirPods 4, 7B21");
});

test("a usual name doesn't spoil the model's", () => {
  expect(deviceReport(mine("AirPods")).report).toContain("Model: AirPods 4");
});

test("asks once how a model goes, after some days", () => {
  const s = mine("Mine");
  const day = 24 * 60 * 60 * 1000;
  expect(asksHowItGoes(s, day)).toBe(false);
  expect(asksHowItGoes(s, day * 2)).toBe(false);
  expect(asksHowItGoes(s, day * 5)).toBe(true);
  askedHowItGoes(s.device!);
  expect(asksHowItGoes(s, day * 9)).toBe(false);
  const pro = makeDemoSnapshot("dark", "airpods_pro");
  asksHowItGoes(pro, day);
  expect(asksHowItGoes(pro, day * 9)).toBe(false);
});
