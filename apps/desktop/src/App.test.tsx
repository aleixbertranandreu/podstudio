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

test("Windows shows only what it can do", async () => {
  open("platform=windows&device=airpods_pro&lang=en");
  expect(screen.queryByRole("radiogroup", { name: "Noise control" })).toBeNull();
  expect(screen.getByRole("button", { name: "Test the microphone" })).toBeTruthy();
  await userEvent.click(screen.getByRole("button", { name: "See how" }));
  expect(await screen.findByRole("button", { name: "Install: Noise control and settings" })).toBeTruthy();
});

test("the driver isn't offered where it can't work, and says why", () => {
  open("platform=windows&view=extras&block=secure_boot");
  const install = screen.getByRole("button", { name: "Install: Noise control and settings" });
  expect((install as HTMLButtonElement).disabled).toBe(true);
  expect(screen.getByText(/turn Secure Boot off/)).toBeTruthy();
  expect(screen.queryByText("Spatial Audio and equalizer")).toBeNull();
});

test("a driver that Windows doesn't start can be removed", () => {
  open("platform=windows&view=extras&driver=stopped");
  expect(screen.getByText(/isn't in test mode/)).toBeTruthy();
  expect(screen.getByRole("button", { name: "Remove: Noise control and settings" })).toBeTruthy();
});

test("with its optional parts, Windows does the rest", () => {
  open("platform=windows&device=airpods_pro&parts=1");
  expect(screen.getByRole("radiogroup", { name: "Noise control" })).toBeTruthy();
});

test("shortcuts are taken from the keyboard", async () => {
  open("platform=windows&view=extras&parts=1");
  await userEvent.click(screen.getByRole("button", { name: "Change noise control: Set" }));
  await userEvent.keyboard("m");
  expect(screen.getByText("Press the keys…")).toBeTruthy();
  await userEvent.keyboard("{Control>}{Alt>}m{/Alt}{/Control}");
  expect(await screen.findByText("Ctrl+Alt+M")).toBeTruthy();
  await userEvent.click(screen.getByRole("button", { name: "Remove the shortcut: Change noise control" }));
  await waitFor(() => expect(screen.queryByText("Ctrl+Alt+M")).toBeNull());
  // Escape stops listening, without leaving the page.
  await userEvent.click(screen.getByRole("button", { name: "Change noise control: Set" }));
  await userEvent.keyboard("{Escape}");
  expect(screen.getByRole("button", { name: "Change noise control: Set" })).toBeTruthy();
});
