import { screen, waitFor, within } from "@testing-library/vue";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";

import type { UpdateCheckDto } from "@/shared/ipc";
import { openInBrowser } from "@/shared/ipc/native";

import { mockApp, renderApp } from "./testing";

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
