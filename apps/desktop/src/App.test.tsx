import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, test } from "vitest";
import { App } from "./App";

function open(query = "") {
  window.history.replaceState(null, "", `/?${query}`);
  return render(<App />);
}
const button = (name: string | RegExp) => screen.getByRole("button", { name });

test.each([
  "airpods", "airpods_open", "airpods_pro", "airpods_max", "beats_buds", "beats_fit",
  "beats_solo", "beats_studio", "beats_wired", "powerbeats_pro",
])("shows %s, with only what they have", (device) => {
  open(`device=${device}`);
  const modes = screen.queryByRole("radiogroup", { name: "Noise control" });
  const none = ["airpods", "airpods_open", "beats_solo", "beats_wired"].includes(device);
  expect(modes === null).toBe(none);
  expect(button("Settings")).toBeTruthy();
});

test("changes the mode", async () => {
  open("device=airpods_pro");
  const transparency = screen.getByRole("radio", { name: "Transparency" });
  await userEvent.click(transparency);
  expect(transparency.getAttribute("aria-checked")).toBe("true");
});

test("goes through every page of the settings and back", async () => {
  open("device=airpods_pro");
  await userEvent.click(button("Settings"));
  for (const page of [/^Press and hold/, /^Spatial Audio/, /^Equalizer/, /^More settings/]) {
    await userEvent.click(await screen.findByRole("button", { name: page }));
    await waitFor(() => expect(screen.getAllByRole("heading", { level: 2 })).toHaveLength(1));
    expect(screen.getByRole("heading", { level: 2 }).textContent).toMatch(page);
    await userEvent.click(button("Back"));
    await waitFor(() => expect(screen.getByRole("heading", { level: 2 }).textContent).toBe("Settings"));
  }
});

test("turns Spatial Audio on", async () => {
  open("device=airpods_pro&view=spatial");
  const [on] = screen.getAllByRole("switch");
  const before = on.getAttribute("aria-checked");
  await userEvent.click(on);
  expect(on.getAttribute("aria-checked")).not.toBe(before);
});

test("tells about a new version until it's closed", async () => {
  open("update=9.0.0");
  expect(screen.getByText("PodStudio 9.0.0 is out")).toBeTruthy();
  await userEvent.click(button("Close"));
  await waitFor(() => expect(screen.queryByText("PodStudio 9.0.0 is out")).toBeNull());
});

test("Windows shows only what it can do", () => {
  open("platform=windows&device=airpods_pro");
  expect(screen.queryByRole("radiogroup", { name: "Noise control" })).toBeNull();
});
