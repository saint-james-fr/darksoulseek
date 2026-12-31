import { screen, waitFor, within } from "@testing-library/vue";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";

import { answerQuestions } from "@/app/testing-confirm";
import { mockApp, needsYouEmpty, renderApp, toastRegion } from "@/app/testing";
import type { NeedsYouView } from "@/shared/ipc";

const view = (overrides: Partial<NeedsYouView> = {}): NeedsYouView => ({
  ...needsYouEmpty,
  ...overrides,
});

it("keeps the filter line to one row, and says so below it when nothing matches", async () => {
  mockApp({
    getNeedsYou: () =>
      view({
        rows: [
          {
            release: 1,
            artist: "Broadcast",
            title: "Tender Buttons",
            thumbUrl: null,
            lastSearchedAt: null,
            waiting: [],
            lanes: [{ lane: "under_your_floor", track: "A2" }],
          },
        ],
        badge: 1,
      }),
  });
  await renderApp("/needs-you?lane=under_your_floor");
  await screen.findByRole("heading", { name: "Under your floor" });

  // A filter matching nothing must not squeeze its empty state into the filter line beside the field.
  await userEvent.type(screen.getByRole("searchbox", { name: "Filter by artist or title" }), "buscme");

  const filters = screen.getByRole("group", { name: "Needs you filters" });
  expect(within(filters).queryByText("Nothing matches")).toBeNull();
  expect(await screen.findByText("Nothing matches")).toBeTruthy();

  await userEvent.click(screen.getByRole("button", { name: "Clear filter" }));
  expect(await screen.findByRole("link", { name: /Tender Buttons/ })).toBeTruthy();
});

it("gives each lane its own address, its own title and its own count", async () => {
  mockApp({
    getNeedsYou: () =>
      view({
        rows: [
          {
            release: 1,
            artist: "Broadcast",
            title: "Tender Buttons",
            thumbUrl: null,
            lastSearchedAt: null,
            waiting: [],
            lanes: [
              { lane: "under_your_floor", track: "A2" },
              { lane: "under_your_floor", track: "B1" },
            ],
          },
          {
            release: 2,
            artist: "Stereolab",
            title: "Dots and Loops",
            thumbUrl: null,
            lastSearchedAt: null,
            waiting: [],
            lanes: [{ lane: "not_found_yet", track: "A1" }],
          },
        ],
        badge: 2,
      }),
  });
  const { router } = await renderApp("/needs-you");

  // The first lane with work in it is where a bare `/needs-you` lands, and the address says so.
  await waitFor(() => {
    expect(router.currentRoute.value.params.lane).toBe("under_your_floor");
  });
  expect(await screen.findByRole("heading", { name: "Under your floor" })).toBeTruthy();
  // The lane has no tab row of its own: the rail is the way between lanes.
  expect(screen.queryByRole("navigation", { name: "Lanes" })).toBeNull();

  // The lane's list names the tracks that put the release there.
  const rows = within(screen.getByRole("list", { name: "Under your floor" })).getAllByRole("listitem");
  expect(rows).toHaveLength(1);
  expect(rows[0]?.textContent).toContain("Broadcast — Tender Buttons");
  expect(rows[0]?.textContent).toContain("2 tracks: A2, B1");
});

it("opens a named lane straight from the address, and says when it does not ring the badge", async () => {
  mockApp({
    getNeedsYou: () =>
      view({
        rows: [
          {
            release: 1,
            artist: "Broadcast",
            title: "Tender Buttons",
            thumbUrl: null,
            lastSearchedAt: null,
            waiting: [],
            lanes: [{ lane: "under_your_floor", track: "A2" }],
          },
          {
            release: 2,
            artist: "Stereolab",
            title: "Dots and Loops",
            thumbUrl: null,
            lastSearchedAt: null,
            waiting: [],
            lanes: [{ lane: "not_found_yet", track: "A1" }],
          },
        ],
        badge: 1,
      }),
  });
  const { router } = await renderApp("/needs-you/not_found_yet");

  // A linked lane is the point: the palette, Help and a bookmark all point at one.
  await waitFor(() => {
    expect(router.currentRoute.value.params.lane).toBe("not_found_yet");
  });
  expect(await screen.findByRole("heading", { name: "No source" })).toBeTruthy();
  // The lane's own explanation; nothing about badges leaks into the page.
  const why = await screen.findByText(/keeps trying, less and less often/);
  expect(why.textContent).not.toContain("badge");

  await router.push("/needs-you/under_your_floor");
  expect(await screen.findByRole("heading", { name: "Under your floor" })).toBeTruthy();
});

it("gives an empty lane the lane's own words rather than a generic line", async () => {
  mockApp({
    getNeedsYou: () =>
      view({
        rows: [
          {
            release: 1,
            artist: "Broadcast",
            title: "Tender Buttons",
            thumbUrl: null,
            lastSearchedAt: null,
            waiting: [],
            lanes: [{ lane: "cant_file", track: null }],
          },
        ],
        badge: 1,
      }),
  });
  await renderApp("/needs-you/contested");

  expect(await screen.findByRole("heading", { name: "Sources disagree" })).toBeTruthy();
  expect(await screen.findByRole("heading", { name: "Nothing to compare" })).toBeTruthy();
  expect(screen.getByText(/No release is waiting on you to choose between two sources/)).toBeTruthy();
});

it("lists a release in the tab that counts it", async () => {
  // The reported bug: "Incomplete tracklist 1" in the tab row, nothing under it. That lane's entry names no track
  // (the reason is the whole album), so the lane must still list the release rather than drop it.
  mockApp({
    getNeedsYou: () =>
      view({
        rows: [
          {
            release: 1,
            artist: "Broadcast",
            title: "Tender Buttons",
            thumbUrl: null,
            lastSearchedAt: null,
            waiting: [],
            lanes: [{ lane: "incomplete_album", track: null }],
          },
        ],
        badge: 1,
      }),
  });
  await renderApp("/needs-you/incomplete_album");

  const rows = within(await screen.findByRole("list", { name: "Incomplete tracklist" })).getAllByRole(
    "listitem",
  );
  expect(rows).toHaveLength(1);
  expect(rows[0]?.textContent).toContain("Broadcast — Tender Buttons");
});

it("sorts with the same artist and title labels as the library list", async () => {
  mockApp({
    getNeedsYou: () =>
      view({
        rows: [
          {
            release: 1,
            artist: "Broadcast",
            title: "Tender Buttons",
            thumbUrl: null,
            lastSearchedAt: null,
            waiting: [],
            lanes: [{ lane: "contested", track: "A1" }],
          },
        ],
        badge: 1,
      }),
  });
  await renderApp("/needs-you?lane=contested");
  await screen.findByRole("heading", { name: "Sources disagree" });

  const sortBy = await screen.findByRole("combobox", { name: "Sort by" });
  const labels = Array.from(sortBy.querySelectorAll("option")).map((option) => option.textContent);
  expect(labels).toContain("Most urgent first");
  expect(labels).toContain("Artist (A–Z)");
  expect(labels).toContain("Artist (Z–A)");
  expect(labels).toContain("Title (A–Z)");
  expect(labels).toContain("Last searched (newest)");
});

it("says so when nothing needs a person", async () => {
  mockApp({ getNeedsYou: () => needsYouEmpty });
  await renderApp("/needs-you");

  expect(await screen.findByRole("heading", { name: "Nothing needs you" })).toBeTruthy();
  expect(screen.queryByRole("navigation", { name: "Lanes" })).toBeNull();
});

it("lets the No source lane retry, pause or skip without opening the release", async () => {
  const calls: string[] = [];
  mockApp({
    getNeedsYou: () =>
      view({
        rows: [
          {
            release: 4,
            artist: "Stereolab",
            title: "Dots and Loops",
            thumbUrl: null,
            lastSearchedAt: Date.now() - 60_000,
            waiting: [],
            lanes: [{ lane: "not_found_yet", track: "A1" }],
          },
        ],
      }),
    searchTrackNow: ({ position }: { position: string }) => {
      calls.push(`hunt ${position}`);
      return null;
    },
    stopHunt: () => {
      calls.push("stop");
      return null;
    },
    skipRelease: () => {
      calls.push("skip");
      return null;
    },
  });
  await renderApp("/needs-you?lane=not_found_yet");

  await userEvent.click(await screen.findByRole("button", { name: "Hunt again" }));
  await userEvent.click(screen.getByRole("button", { name: "Stop" }));
  await userEvent.click(screen.getByRole("button", { name: "Skip" }));

  expect(calls).toEqual(["hunt A1", "stop", "skip"]);
  // The row leaves the lane once the store answers: the toast is what says where it went.
  expect(toastRegion().getByText("Hunt stopped")).toBeTruthy();
  const skipped = await toastRegion().findByRole("group", { name: "Release skipped" });
  expect(skipped.textContent).toContain("Stereolab — Dots and Loops");
});

const unfound = (release: number, title: string) => ({
  release,
  artist: "Broadcast",
  title,
  thumbUrl: null,
  lastSearchedAt: null,
  waiting: [],
  lanes: [{ lane: "not_found_yet" as const, track: "A1" }],
});

it("skips the ticked releases only once confirmed, and only those the filter shows", async () => {
  const skipRelease = vi.fn(() => null);
  const { confirm, asked } = answerQuestions(false);
  mockApp({
    getNeedsYou: () => view({ rows: [unfound(1, "Tender Buttons"), unfound(2, "Haha Sound")] }),
    skipRelease,
  });
  await renderApp("/needs-you/not_found_yet");

  await userEvent.click(await screen.findByRole("checkbox", { name: "Select every row" }));
  await userEvent.type(screen.getByRole("searchbox", { name: "Filter by artist or title" }), "haha");
  const bar = () => within(screen.getByRole("toolbar", { name: "Selection" }));
  await userEvent.click(bar().getByRole("button", { name: "Skip" }));
  expect(await asked()).toBe("Skip 1 release? Its tracks will no longer be hunted.");
  expect(skipRelease).not.toHaveBeenCalled();

  confirm.mockReturnValue(true);
  await userEvent.click(bar().getByRole("button", { name: "Skip" }));

  await waitFor(() => {
    expect(skipRelease.mock.calls).toEqual([[{ releaseId: 2 }]]);
  });
  confirm.mockRestore();
});

it("offers no selection on a lane that is decided on the release page", async () => {
  mockApp({
    getNeedsYou: () =>
      view({
        rows: [{ ...unfound(1, "Tender Buttons"), lanes: [{ lane: "under_your_floor", track: "A2" }] }],
      }),
  });
  await renderApp("/needs-you/under_your_floor");

  await screen.findByRole("link", { name: /Tender Buttons/ });
  expect(screen.queryByRole("checkbox")).toBeNull();
});

it("names the release and the verb when a row action is refused, and forgets it on the next try", async () => {
  let refusing = true;
  mockApp({
    getNeedsYou: () => view({ rows: [unfound(1, "Tender Buttons")] }),
    stopHunt: () => {
      if (refusing) {
        throw new Error("store busy");
      }
      return null;
    },
  });
  await renderApp("/needs-you/not_found_yet");

  await userEvent.click(await screen.findByRole("button", { name: "Stop" }));
  const refusal = await screen.findByRole("alert");
  expect(refusal.textContent).toContain("Could not stop the hunt for Broadcast — Tender Buttons");
  expect(refusal.textContent).toContain("store busy");

  refusing = false;
  await userEvent.click(screen.getByRole("button", { name: "Stop" }));
  expect(await toastRegion().findByText("Hunt stopped")).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
});

it("reports a bulk run that ends after the user has moved on", async () => {
  let finish: (value: null) => void = () => undefined;
  const answer = new Promise<null>((resolve) => {
    finish = resolve;
  });
  mockApp({
    getNeedsYou: () => view({ rows: [unfound(1, "Tender Buttons")] }),
    stopHunt: () => answer,
  });
  const { router } = await renderApp("/needs-you/not_found_yet");

  await userEvent.click(await screen.findByRole("checkbox", { name: "Select every row" }));
  const bar = within(screen.getByRole("toolbar", { name: "Selection" }));
  await userEvent.click(bar.getByRole("button", { name: "Stop" }));
  await router.push("/transfers");
  await screen.findByRole("heading", { name: "Transfers" });

  finish(null);
  expect(await toastRegion().findByText("1 hunt stopped")).toBeTruthy();
});

it("offers the shared row density, keeps the lane's track line in compact, and remembers it", async () => {
  mockApp({ getNeedsYou: () => view({ rows: [unfound(1, "Tender Buttons")] }) });
  await renderApp("/needs-you/not_found_yet");

  await screen.findByRole("link", { name: /Tender Buttons/ });
  await userEvent.click(screen.getByRole("radio", { name: "Compact" }));

  const row = screen.getByRole("link", { name: /Tender Buttons/ }).closest(".list-row");
  expect(row?.getAttribute("data-density")).toBe("compact");
  // The track line is the lane's own state, so Compact keeps it.
  expect(row?.textContent).toContain("1 track: A1");
  expect(localStorage.getItem("darksoulseek.list_density")).toBe("compact");
});

it("names the files that wait for the library, and what they wait for once", async () => {
  const reason = "the library folder at /music is empty or not available. Put any file in it first";
  const row = (release: number, title: string, file: string) => ({
    release,
    artist: "Broadcast",
    title,
    thumbUrl: null,
    lastSearchedAt: null,
    waiting: [{ track: "A2", file, reason }],
    lanes: [{ lane: "waiting_to_file", track: "A2" }],
  });
  mockApp({
    getNeedsYou: () =>
      view({
        rows: [row(1, "Tender Buttons", "02 Black Cat.flac"), row(2, "Haha Sound", "02 Pendulum.flac")],
        badge: 2,
      }),
  });
  await renderApp("/needs-you");

  const rows = within(await screen.findByRole("list", { name: "Waiting to be filed" })).getAllByRole(
    "listitem",
  );
  expect(rows[0]?.textContent).toContain("02 Black Cat.flac");
  expect(rows[1]?.textContent).toContain("02 Pendulum.flac");
  expect(
    screen.getAllByText(/^The library folder at \/music is empty.*Put any file in it first\.$/),
  ).toHaveLength(1);
});
