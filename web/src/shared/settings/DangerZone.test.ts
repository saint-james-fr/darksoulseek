import { screen, within } from "@testing-library/vue";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";

import { events } from "@/shared/ipc";
import { mockApp, nothingRunning, renderApp, toastRegion, stopped } from "@/app/testing";

it("offers every stop even when nothing seems to be running, and says when nothing was", async () => {
  mockApp({ getRunning: () => nothingRunning, clearSearchQueue: () => stopped({}) });
  await renderApp("/settings?section=danger");

  const zone = await screen.findByRole("region", { name: "Danger zone" });
  const clear = await within(zone).findByRole("button", { name: "Clear search queue" });
  // The counts are only as fresh as the last read: a stop that waits for them is no escape hatch.
  expect(clear.hasAttribute("disabled")).toBe(false);
  // Stopping work is destructive: every one of these is the danger variant, not a neutral button.
  expect(clear.getAttribute("data-variant")).toBe("danger");
  const downloads = within(zone).getByRole("button", { name: "Cancel all downloads" });
  expect(downloads.hasAttribute("disabled")).toBe(false);
  expect(downloads.getAttribute("data-variant")).toBe("danger");
  const automation = within(zone).getByRole("button", { name: "Stop all automation" });
  expect(automation.hasAttribute("disabled")).toBe(false);
  expect(automation.getAttribute("data-variant")).toBe("danger");
  // And each action is the row's trailing control, vertically centered with its copy.
  for (const button of [clear, downloads, automation]) {
    expect(button.closest("[data-layout]")?.getAttribute("data-layout")).toBe("inline");
  }

  await userEvent.click(clear);
  expect(screen.getByText("Clear the search queue now?")).toBeTruthy();
  await userEvent.click(screen.getByRole("button", { name: "Yes, clear" }));
  expect(await toastRegion().findByRole("group", { name: "Nothing was running" })).toBeTruthy();
});

it("counts what is running now, not at the first visit", async () => {
  let running = nothingRunning;
  mockApp({ getRunning: () => running });
  const { router } = await renderApp("/settings?section=danger");
  expect(await screen.findByText("0 downloading")).toBeTruthy();

  running = { ...nothingRunning, transfers: 4 };
  await events.notice.emit({ kind: "release_changed", release: 7 });
  expect(await screen.findByText("4 downloading")).toBeTruthy();

  await router.push("/transfers");
  running = { ...nothingRunning, transfers: 9 };
  await router.push("/settings?section=danger");
  expect(await screen.findByText("9 downloading")).toBeTruthy();
});

it("offers to try again when it cannot read what is running", async () => {
  let broken = true;
  mockApp({
    getRunning: () => {
      if (broken) {
        throw new Error("the store is busy");
      }
      return nothingRunning;
    },
  });
  await renderApp("/settings?section=danger");
  const retry = await screen.findByRole("button", { name: "Try again" });

  broken = false;
  await userEvent.click(retry);

  expect(await screen.findByRole("button", { name: "Cancel all downloads" })).toBeTruthy();
});

it("says that downloads keep running unless the box is ticked", async () => {
  const stopAllAutomation = vi.fn(() => stopped({ automationOff: true }));
  mockApp({ getRunning: () => ({ ...nothingRunning, transfers: 2 }), stopAllAutomation });
  await renderApp("/settings?section=danger");

  await userEvent.click(await screen.findByRole("button", { name: "Stop all automation" }));
  expect(screen.getByText("Turn auto off and clear searches? Downloads keep running.")).toBeTruthy();
  await userEvent.click(screen.getByRole("button", { name: "Yes, stop" }));

  expect(stopAllAutomation).toHaveBeenCalledWith({ cancelDownloads: false });
});

it("asks before clearing the hunts, and says what it stopped", async () => {
  const clearSearchQueue = vi.fn(() => stopped({ hunts: 3 }));
  mockApp({
    getRunning: () => ({ ...nothingRunning, hunts: 3 }),
    clearSearchQueue,
  });
  await renderApp("/settings?section=danger");

  await userEvent.click(await screen.findByRole("button", { name: "Clear search queue" }));
  expect(clearSearchQueue).not.toHaveBeenCalled();
  expect(screen.getByText("Clear 3 hunts now?")).toBeTruthy();

  await userEvent.click(screen.getByRole("button", { name: "Yes, clear" }));

  expect(clearSearchQueue).toHaveBeenCalledTimes(1);
  const toast = await toastRegion().findByRole("group", { name: "3 hunts cleared" });
  // The sentence that matters: this is not a delete.
  expect(toast.textContent).toContain("Nothing in your library was deleted.");
});

it("cancels the downloads and says how many stopped", async () => {
  const cancelAllDownloads = vi.fn(() => stopped({ transfers: 2 }));
  mockApp({
    getRunning: () => ({ ...nothingRunning, transfers: 2 }),
    cancelAllDownloads,
  });
  await renderApp("/settings?section=danger");

  await userEvent.click(await screen.findByRole("button", { name: "Cancel all downloads" }));
  await userEvent.click(screen.getByRole("button", { name: "Yes, cancel" }));

  expect(cancelAllDownloads).toHaveBeenCalledTimes(1);
  expect(await toastRegion().findByRole("group", { name: "2 downloads stopped" })).toBeTruthy();
});

it("turns the stages off, and takes the downloads only when the box is ticked", async () => {
  const stopAllAutomation = vi.fn(() => stopped({ automationOff: true, hunts: 1, transfers: 1 }));
  mockApp({
    getRunning: () => ({
      hunts: 1,
      transfers: 1,
      autoSearch: true,
      autoTransfer: false,
    }),
    stopAllAutomation,
  });
  await renderApp("/settings?section=danger");

  await userEvent.click(await screen.findByRole("checkbox", { name: "Also cancel active downloads" }));
  await userEvent.click(screen.getByRole("button", { name: "Stop all automation" }));
  await userEvent.click(screen.getByRole("button", { name: "Yes, stop" }));

  expect(stopAllAutomation).toHaveBeenCalledWith({ cancelDownloads: true });
  expect(
    await toastRegion().findByRole("group", {
      name: "Automatic stages are off; 1 hunt cleared; 1 download stopped",
    }),
  ).toBeTruthy();
});

it("says so when a stop did not finish", async () => {
  mockApp({
    getRunning: () => ({ ...nothingRunning, hunts: 1 }),
    clearSearchQueue: () => stopped({ hunts: 0, failures: ["release 4: database is locked"] }),
  });
  await renderApp("/settings?section=danger");

  await userEvent.click(await screen.findByRole("button", { name: "Clear search queue" }));
  await userEvent.click(screen.getByRole("button", { name: "Yes, clear" }));

  const toast = await toastRegion().findByRole("group", { name: "1 could not be stopped" });
  expect(toast.dataset.tone).toBe("warning");
  expect(toast.textContent).toContain("release 4: database is locked");
});
