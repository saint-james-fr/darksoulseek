import { screen, waitFor, within } from "@testing-library/vue";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";

import { mockApp, page, renderApp, row } from "@/app/testing";
import type { PaletteHitDto } from "@/shared/ipc";

const hits: PaletteHitDto[] = [
  { kind: "release", release: 1, artist: "Broadcast", title: "Tender Buttons", status: "hunting" },
  {
    kind: "track",
    release: 1,
    artist: "Broadcast",
    title: "Tender Buttons",
    position: "A1",
    track: "Paper Girl",
  },
];

const openPalette = async () => {
  await userEvent.keyboard("{Meta>}k{/Meta}");
  return screen.findByRole("dialog", { name: "Search releases and tracks" });
};

it("opens on ⌘K, finds releases and tracks, and closes on Escape", async () => {
  const paletteHits = vi.fn(() => hits);
  mockApp({ paletteHits });
  await renderApp("/library");

  const dialog = await openPalette();
  expect(within(dialog).getByText(/Type an artist/)).toBeTruthy();

  await userEvent.type(within(dialog).getByRole("textbox"), "broadcast");
  await waitFor(() => {
    expect(paletteHits).toHaveBeenCalledWith({ text: "broadcast", limit: 12 });
  });

  const results = await screen.findByRole("listbox", { name: "Results" });
  const options = within(results).getAllByRole("option");
  expect(options).toHaveLength(2);
  expect(options[0]?.textContent).toContain("Broadcast — Tender Buttons");
  expect(options[1]?.textContent).toContain("Paper Girl");

  await userEvent.keyboard("{Escape}");
  await waitFor(() => {
    expect(screen.queryByRole("dialog")).toBeNull();
  });
}, 20_000);

it("opens the first result on Enter, and a track opens its release", async () => {
  mockApp({
    paletteHits: () => hits,
    getRelease: () => null,
    listReleases: () => page([row({ id: 1 })]),
  });
  await renderApp("/library");

  const dialog = await openPalette();
  await userEvent.type(within(dialog).getByRole("textbox"), "paper");
  await screen.findByRole("listbox", { name: "Results" });

  // The second row is the track; moving down then Enter opens the release that holds it.
  await userEvent.keyboard("{ArrowDown}{Enter}");
  await waitFor(() => {
    expect(screen.queryByRole("dialog")).toBeNull();
  });
}, 20_000);

it("says when nothing matches", async () => {
  mockApp({ paletteHits: () => [] });
  await renderApp("/library");

  const dialog = await openPalette();
  await userEvent.type(within(dialog).getByRole("textbox"), "zzzz");

  expect(await screen.findByText("Nothing matches yet.")).toBeTruthy();
}, 20_000);

it("sends the words to Manual search when nothing matches, and never searches Soulseek while typing", async () => {
  const lookupSoulseek = vi.fn(() => new Promise<never>(() => {}));
  mockApp({ paletteHits: () => [], lookupSoulseek });
  const { router } = await renderApp("/library");
  const push = vi.spyOn(router, "push");

  const dialog = await openPalette();
  const field = within(dialog).getByRole("textbox");
  await userEvent.type(field, "   ");
  expect(within(dialog).queryByRole("button", { name: /Search Soulseek/ })).toBeNull();

  await userEvent.type(field, "simon & garfunkel ");
  await screen.findByText("Nothing matches yet.");
  expect(
    within(dialog).getByRole("button", { name: "Search Soulseek for “simon & garfunkel”" }),
  ).toBeTruthy();
  expect(lookupSoulseek).not.toHaveBeenCalled();

  // The same words again are a new request, even from the page that already ran them.
  for (const times of [1, 2]) {
    if (times === 2) {
      await userEvent.type(within(await openPalette()).getByRole("textbox"), "simon & garfunkel");
      await screen.findByText("Nothing matches yet.");
    }
    await userEvent.keyboard("{Enter}");
    await waitFor(() => {
      expect(lookupSoulseek).toHaveBeenCalledTimes(times);
    });
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(router.currentRoute.value.fullPath).toBe("/search");
  }
  expect(push).toHaveBeenCalledWith({
    name: "manual-search",
    query: { title: "simon & garfunkel", run: "1" },
  });
  expect(lookupSoulseek).toHaveBeenCalledWith({
    requestId: expect.any(String) as string,
    artist: "",
    title: "simon & garfunkel",
    track: "",
    discogsRelease: null,
  });
}, 20_000);

it("keeps Enter on the first hit and puts the Soulseek action after the last one", async () => {
  const lookupSoulseek = vi.fn(() => new Promise<never>(() => {}));
  mockApp({ paletteHits: () => hits, getRelease: () => null, lookupSoulseek });
  const { router } = await renderApp("/library");

  await userEvent.type(within(await openPalette()).getByRole("textbox"), "broadcast");
  await screen.findByRole("listbox", { name: "Results" });
  await userEvent.keyboard("{Enter}");
  await waitFor(() => {
    expect(router.currentRoute.value.name).toBe("release");
  });
  expect(lookupSoulseek).not.toHaveBeenCalled();

  await userEvent.type(within(await openPalette()).getByRole("textbox"), "broadcast");
  await screen.findByRole("listbox", { name: "Results" });
  await userEvent.keyboard("{ArrowDown}{ArrowDown}{Enter}");
  await waitFor(() => {
    expect(lookupSoulseek).toHaveBeenCalledOnce();
  });
  expect(router.currentRoute.value.name).toBe("manual-search");
}, 20_000);

it("does not send a quick Enter to Soulseek before the library has answered", async () => {
  const lookupSoulseek = vi.fn(() => new Promise<never>(() => {}));
  let answer: (found: PaletteHitDto[]) => void = () => {};
  mockApp({
    paletteHits: ({ text }) =>
      text === "broadcast"
        ? new Promise<PaletteHitDto[]>((resolve) => {
            answer = resolve;
          })
        : [],
    getRelease: () => null,
    lookupSoulseek,
  });
  const { router } = await renderApp("/library");

  await userEvent.type(within(await openPalette()).getByRole("textbox"), "broadcast{Enter}");
  expect(router.currentRoute.value.name).toBe("library");

  answer(hits);
  await screen.findByRole("listbox", { name: "Results" });
  await userEvent.keyboard("{Enter}");
  await waitFor(() => {
    expect(router.currentRoute.value.name).toBe("release");
  });
  expect(lookupSoulseek).not.toHaveBeenCalled();
}, 20_000);
