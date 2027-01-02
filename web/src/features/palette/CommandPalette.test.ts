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

/** A search that stays open: these tests only ask whether one was started. */
const startedSearch = () => vi.fn(() => new Promise<never>(() => {}));

const openPalette = async () => {
  await userEvent.keyboard("{Control>}k{/Control}");
  return screen.findByRole("dialog", { name: "Search releases and tracks" });
};

it("opens on its shortcut, finds releases and tracks, and closes on Escape", async () => {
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

it("offers Soulseek only for typed words, and never searches it while typing", async () => {
  const lookupSoulseek = startedSearch();
  mockApp({ paletteHits: () => [], lookupSoulseek });
  await renderApp("/library");

  const dialog = await openPalette();
  const field = within(dialog).getByRole("textbox");
  await userEvent.type(field, "   ");
  expect(within(dialog).queryByRole("button", { name: /Search Soulseek/ })).toBeNull();

  await userEvent.type(field, "simon & garfunkel ");
  expect(
    within(dialog).getByRole("button", { name: "Search Soulseek for “simon & garfunkel”" }),
  ).toBeTruthy();
  await screen.findByText("Nothing matches yet.");
  expect(lookupSoulseek).not.toHaveBeenCalled();
}, 20_000);

it("runs the words in Manual search on Enter when nothing matches", async () => {
  const lookupSoulseek = startedSearch();
  mockApp({ paletteHits: () => [], lookupSoulseek });
  const { router } = await renderApp("/library");

  await userEvent.type(within(await openPalette()).getByRole("textbox"), "simon & garfunkel");
  await screen.findByText("Nothing matches yet.");
  await userEvent.keyboard("{Enter}");

  await waitFor(() => {
    expect(lookupSoulseek).toHaveBeenCalledWith({
      requestId: expect.any(String) as string,
      artist: "",
      title: "simon & garfunkel",
      track: "",
      discogsRelease: null,
    });
  });
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(router.currentRoute.value.name).toBe("manual-search");
}, 20_000);

it("keeps Enter on the first hit and puts the Soulseek action after the last one", async () => {
  const lookupSoulseek = startedSearch();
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
  const lookupSoulseek = startedSearch();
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

it("opens a pasted Discogs release link in Manual search without a Soulseek search", async () => {
  const lookupSoulseek = startedSearch();
  const fetchDiscogsRelease = vi.fn(() => new Promise<never>(() => {}));
  mockApp({ paletteHits: () => [], lookupSoulseek, fetchDiscogsRelease });
  const { router } = await renderApp("/library");

  const dialog = await openPalette();
  await userEvent.click(within(dialog).getByRole("textbox"));
  await userEvent.paste("https://www.discogs.com/release/2911293-Michael-Jackson-Thriller");
  expect(
    within(dialog).getByRole("button", { name: "Open this Discogs release in Manual search" }),
  ).toBeTruthy();
  expect(within(dialog).queryByRole("button", { name: /Search Soulseek/ })).toBeNull();
  await screen.findByText("Nothing matches yet.");
  await userEvent.keyboard("{Enter}");

  await waitFor(() => {
    expect(fetchDiscogsRelease).toHaveBeenCalledWith({ discogsRelease: 2911293 });
  });
  expect(router.currentRoute.value.name).toBe("manual-search");
  expect(lookupSoulseek).not.toHaveBeenCalled();
}, 20_000);
