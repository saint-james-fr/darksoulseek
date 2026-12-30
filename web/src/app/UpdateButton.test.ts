import { screen, waitFor, within } from "@testing-library/vue";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";

import type { UpdateCheckDto } from "@/shared/ipc";
import { openInBrowser } from "@/shared/ipc/native";

import { mockApp, renderApp, toastRegion } from "./testing";

vi.mock("@/shared/ipc/native", async (original) => ({
  ...(await original<object>()),
  openInBrowser: vi.fn(() => Promise.resolve()),
}));

const NOTES = "https://github.com/saint-james-fr/darksoulseek/releases/tag/v3.5.0";
const DMG = "https://github.com/saint-james-fr/darksoulseek/releases/download/v3.5.0/app.dmg";
const COMMAND = "docker compose pull && docker compose up -d";

const available = (over: Partial<UpdateCheckDto> = {}): UpdateCheckDto => ({
  status: "available",
  current: "3.4.0",
  latest: "3.5.0",
  notesUrl: NOTES,
  action: { kind: "open_url", url: DMG },
  detail: null,
  ...over,
});

/** The mark is in the rail and in the phone's top bar; CSS shows one of them. */
const rail = () => within(screen.getByRole("navigation", { name: "Main" }));
const MARK = { name: "Update available: 3.5.0" };

it("marks a new version at launch, on any page, and links to the download and the notes", async () => {
  mockApp({ checkForUpdate: () => available() });
  await renderApp("/library");

  const mark = await rail().findByRole("button", MARK);
  const panel = document.getElementById(mark.getAttribute("popovertarget") ?? "") as HTMLElement;
  expect(panel.hasAttribute("popover")).toBe(true);
  expect(panel.textContent).toContain("Version 3.5.0 is available");
  expect(panel.textContent).toContain("You have 3.4.0.");
  // The phone's top bar has its own mark, on its own panel.
  expect(screen.getAllByRole("button", MARK)).toHaveLength(2);

  await userEvent.click(within(panel).getByRole("button", { name: "Download", hidden: true }));
  expect(openInBrowser).toHaveBeenLastCalledWith(DMG);
  await userEvent.click(within(panel).getByRole("button", { name: "Release notes", hidden: true }));
  expect(openInBrowser).toHaveBeenLastCalledWith(NOTES);
});

it("gives a container the command to run, and no download", async () => {
  mockApp({
    checkForUpdate: () =>
      available({
        action: {
          kind: "show_pull",
          image: "ghcr.io/saint-james-fr/darksoulseek:3.5.0",
          compose_hint: COMMAND,
        },
      }),
  });
  await renderApp("/library");

  await rail().findByRole("button", MARK);
  expect(rail().getByText(COMMAND)).toBeTruthy();
  expect(rail().queryByRole("button", { name: "Download", hidden: true })).toBeNull();
});

it.each(["up_to_date", "unknown"] as const)("shows no mark when the answer is %s", async (status) => {
  const checkForUpdate = vi.fn(() => available({ status, action: null }));
  mockApp({ checkForUpdate });
  await renderApp("/library");
  await screen.findByRole("heading", { name: "Collection" });
  await waitFor(() => {
    expect(checkForUpdate).toHaveBeenCalled();
  });
  expect(screen.queryByRole("button", { name: /Update available/ })).toBeNull();
});

it("says why a link did not open", async () => {
  vi.mocked(openInBrowser).mockRejectedValueOnce(new Error("no default browser"));
  mockApp({ checkForUpdate: () => available() });
  await renderApp("/library");
  await rail().findByRole("button", MARK);
  await userEvent.click(rail().getByRole("button", { name: "Release notes", hidden: true }));

  const alert = await toastRegion().findByRole("alert");
  expect(alert.textContent).toContain("The browser did not open");
  expect(alert.textContent).toContain("no default browser");
});

it("takes Copied back after a moment, and says why a copy failed", async () => {
  const user = userEvent.setup();
  mockApp({
    checkForUpdate: () =>
      available({ action: { kind: "show_pull", image: "darksoulseek:3.5.0", compose_hint: COMMAND } }),
  });
  await renderApp("/library");
  await rail().findByRole("button", MARK);
  const button = (name: string) => rail().getByRole("button", { name, hidden: true });
  const writeText = vi.spyOn(navigator.clipboard, "writeText");

  vi.useFakeTimers({ shouldAdvanceTime: true });
  try {
    await user.click(button("Copy"));
    expect(button("Copied")).toBeTruthy();
    await vi.advanceTimersByTimeAsync(2_000);
    expect(button("Copy")).toBeTruthy();
  } finally {
    vi.useRealTimers();
  }

  writeText.mockRejectedValueOnce(new Error("clipboard blocked"));
  await user.click(button("Copy"));
  const alert = await toastRegion().findByRole("alert");
  expect(alert.textContent).toContain("Could not copy the command");
  expect(alert.textContent).toContain("clipboard blocked");
});
