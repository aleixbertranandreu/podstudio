import { expect, test, vi } from "vitest";
import { isNewer, latestVersion } from "./updates";

test("tells which version comes after", () => {
  expect(isNewer("3.4.0", "3.3.9")).toBe(true);
  expect(isNewer("3.10.0", "3.9.0")).toBe(true);
  expect(isNewer("v4.0.0", "3.9.9")).toBe(true);
  expect(isNewer("3.3.0", "3.3.0")).toBe(false);
  expect(isNewer("3.2.9", "3.3.0")).toBe(false);
  for (const odd of ["", "undefined", "3.4", "3.4.0-beta"]) expect(isNewer(odd, "3.3.0")).toBe(false);
});

test("asks once a day, and goes on when offline", async () => {
  const day = 24 * 60 * 60 * 1000;
  const ask = vi.fn(async () => new Response(JSON.stringify({ tag_name: "v3.4.0" })));
  vi.stubGlobal("fetch", ask);
  expect(await latestVersion(day * 100)).toBe("3.4.0");
  expect(await latestVersion(day * 100 + 1000)).toBe("3.4.0");
  expect(ask).toHaveBeenCalledTimes(1);
  ask.mockRejectedValueOnce(new Error("offline"));
  expect(await latestVersion(day * 102)).toBe("3.4.0");
  expect(ask).toHaveBeenCalledTimes(2);
  // The clock was wrong before.
  await latestVersion(day);
  expect(ask).toHaveBeenCalledTimes(3);
});
