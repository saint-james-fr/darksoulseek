import { screen } from "@testing-library/vue";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";

import { mockApp, renderApp, toastRegion } from "@/app/testing";

it("lists what the app is retrying, with the attempt and the next try", async () => {
  const now = Date.now();
  mockApp({
    getHandling: () => [
      {
        release: 7,
        artist: "Broadcast",
        title: "Tender Buttons",
        thumbUrl: null,
        track: "A2",
        attempts: 2,
        nextTryAt: now + 25 * 60_000,
      },
    ],
  });
  await renderApp("/handling");

  expect(await screen.findByRole("heading", { level: 1, name: "Handling" })).toBeTruthy();
  const list = await screen.findByRole("list");
  expect(list.textContent).toContain("Broadcast — Tender Buttons");
  expect(list.textContent).toContain("A2");
  expect(list.textContent).toContain("Attempt 2 of 5");
  expect(screen.getByRole("button", { name: "Try now" })).toBeTruthy();
});

it("says nothing is being retried rather than leaving a gap", async () => {
  mockApp({ getHandling: () => [] });
  await renderApp("/handling");

  expect(await screen.findByRole("heading", { name: "Nothing to retry" })).toBeTruthy();
  expect(screen.getByText(/Nothing is being retried/)).toBeTruthy();
  // No rows, so nothing for a density to change.
  expect(screen.queryByRole("radiogroup", { name: "Row density" })).toBeNull();
});

it("retries a release once, however many of its tracks are ticked", async () => {
  const retryRelease = vi.fn(() => null);
  const failing = (track: string) => ({
    release: 7,
    artist: "Broadcast",
    title: "Tender Buttons",
    thumbUrl: null,
    track,
    attempts: 2,
    nextTryAt: null,
  });
  mockApp({ getHandling: () => [failing("A1"), failing("A2")], retryRelease });
  await renderApp("/handling");

  await userEvent.click(await screen.findByRole("checkbox", { name: "Select every row" }));
  await userEvent.click(screen.getByRole("button", { name: "Try selected now" }));

  expect(await toastRegion().findByText("1 retry started")).toBeTruthy();
  expect(retryRelease).toHaveBeenCalledTimes(1);
  expect(screen.queryByRole("toolbar", { name: "Selection" })).toBeNull();
});

it("says which retry was refused and why, and takes that back when the user tries again", async () => {
  let offline = true;
  mockApp({
    getHandling: () => [
      {
        release: 7,
        artist: "Broadcast",
        title: "Tender Buttons",
        thumbUrl: null,
        track: "A1",
        attempts: 2,
        nextTryAt: null,
      },
    ],
    retryRelease: () => {
      if (offline) {
        throw new Error("engine offline");
      }
      return null;
    },
  });
  await renderApp("/handling");

  await userEvent.click(await screen.findByRole("button", { name: "Try now" }));
  const refusal = await screen.findByRole("alert");
  expect(refusal.textContent).toContain("Could not retry Broadcast — Tender Buttons");
  expect(refusal.textContent).toContain("engine offline");

  offline = false;
  await userEvent.click(screen.getByRole("button", { name: "Try now" }));
  expect(await toastRegion().findByText("Retry started")).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
});

it("toggles the row density and keeps the track and retry reason in compact", async () => {
  const now = Date.now();
  mockApp({
    getHandling: () => [
      {
        release: 7,
        artist: "Broadcast",
        title: "Tender Buttons",
        thumbUrl: null,
        track: "A2",
        attempts: 2,
        nextTryAt: now + 25 * 60_000,
      },
    ],
  });
  await renderApp("/handling");

  await screen.findByRole("link", { name: /Tender Buttons/ });
  await userEvent.click(screen.getByRole("radio", { name: "Compact" }));

  const row = screen.getByRole("link", { name: /Tender Buttons/ }).closest(".list-row");
  expect(row?.getAttribute("data-density")).toBe("compact");
  expect(row?.textContent).toContain("A2");
  expect(row?.textContent).toContain("Attempt 2 of 5");
  expect(localStorage.getItem("darksoulseek.list_density")).toBe("compact");
});
