import { screen, waitFor, within } from "@testing-library/vue";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";

import { answerQuestions } from "@/app/testing-confirm";
import { mockApp, onboarded, renderApp, toastRegion } from "@/app/testing";
import type { MaintenanceAppliedDto, MaintenanceApplyOptions } from "@/shared/ipc";

import { allDone, health, maintenance, openLane, scanned } from "./maintenance-page-fixtures";

/** What the destructive actions of Maintenance send, and that a refused question sends nothing. */

afterEach(() => {
  vi.restoreAllMocks();
});

type Applied = { jsonPath: string; options: MaintenanceApplyOptions };

const applied = (overrides: Partial<MaintenanceAppliedDto> = {}): MaintenanceAppliedDto => ({
  tagged: [{ release: 1, position: "A2" }],
  deleted: ["/lib/Album/one.mp3", "/lib/Album/two.mp3"],
  cleared: [{ release: 1, position: "B1" }],
  tagChangesLeft: 0,
  deletionsLeft: 0,
  canceled: false,
  failed: [],
  ...overrides,
});

const broken = {
  ...health().rows[1],
  album: "Ghost Album",
  position: "B1",
  file: "Ghost.flac",
  path: "/lib/Album/Ghost.flac",
  class: "missing_file",
};

/** A report with something behind each box of the bulk plan. */
const fullPlan = (jsonPath = "/data/maintenance.json") => {
  const found = health();
  return {
    ...maintenance(),
    jsonPath,
    tagChanges: 1,
    deletions: 2,
    health: {
      ...found,
      summary: { ...found.summary, missingFile: 1 },
      rows: [...found.rows, broken],
    } as ReturnType<typeof health>,
  };
};

const openPlan = async () => {
  const lanes = within(screen.getByRole("navigation", { name: "Maintenance" }));
  await userEvent.click(lanes.getByRole("link", { name: /Bulk plan/ }));
};

const selectionBar = () => within(screen.getByRole("toolbar", { name: "Selection" }));

it("drops the other copies and keeps the one the user chose", async () => {
  const dropDuplicateCopy = vi.fn(() => null);
  await scanned({ dropDuplicateCopy });
  await openLane(/Duplicates/);
  await userEvent.click(await screen.findByRole("button", { name: "Review copies" }));
  await userEvent.click(screen.getByRole("checkbox", { name: /^Keep .*b\.flac$/ }));
  // Only the daemon serves the files, so the desktop window offers no preview that cannot play.
  expect(screen.queryByRole("button", { name: /^Play/ })).toBeNull();

  const refused = answerQuestions(false);
  await userEvent.click(screen.getByRole("button", { name: "Drop other copies" }));
  const question = await refused.asked();
  expect(question).toContain("Keep: b.flac");
  expect(question.split("Keep: b.flac")[1]).toContain("a.flac");
  expect(dropDuplicateCopy).not.toHaveBeenCalled();

  answerQuestions(true);
  await userEvent.click(screen.getByRole("button", { name: "Drop other copies" }));
  await toastRegion().findByRole("group", { name: "Dropped 1 copy" });
  expect(dropDuplicateCopy.mock.calls).toEqual([
    [{ release: 1, keeperPath: "/lib/Album/b.flac", dropPath: "/lib/Album/a.flac" }],
  ]);
});

/** A release with several tracks of one name is common: "Untitled". */
const untitled = (...groups: string[][]) => ({
  ...maintenance(),
  health: {
    ...health(),
    duplicates: groups.map((names) => ({
      release: 1,
      title: "Untitled",
      copies: names.length,
      creditedVariant: false,
      copyPaths: names.map((name, index) => ({
        position: `A${String(index + 1)}`,
        path: `/lib/Album/${name}.flac`,
      })),
    })),
  },
});

const review = async (index: number) => {
  const buttons = await screen.findAllByRole("button", { name: "Review copies" });
  await userEvent.click(buttons[index] as HTMLElement);
};

it("keeps one copy in each of two groups with the same title", async () => {
  const dropDuplicateCopy = vi.fn(() => null);
  await scanned({
    libraryMaintenance: () => untitled(["x1", "x2"], ["y1", "y2"]),
    dropDuplicateCopy,
  });
  await openLane(/Duplicates/);
  await review(0);
  await review(1);
  await userEvent.click(screen.getByRole("button", { name: "Drop other copies" }));

  await toastRegion().findByRole("group", { name: "Dropped 1 copy" });
  expect(dropDuplicateCopy.mock.calls).toEqual([
    [{ release: 1, keeperPath: "/lib/Album/y1.flac", dropPath: "/lib/Album/y2.flac" }],
  ]);
  expect(screen.getAllByRole("button", { name: "Review copies" })).toHaveLength(1);
});

it("tries again only the copies still there when one could not be dropped", async () => {
  let locked = true;
  const dropDuplicateCopy = vi.fn(({ dropPath }: { dropPath: string }) => {
    if (locked && dropPath.endsWith("x3.flac")) {
      throw new Error("the file is open elsewhere");
    }
    return null;
  });
  await scanned({ libraryMaintenance: () => untitled(["x1", "x2", "x3"]), dropDuplicateCopy });
  await openLane(/Duplicates/);
  await review(0);
  await userEvent.click(screen.getByRole("button", { name: "Drop other copies" }));
  expect((await toastRegion().findByRole("alert")).textContent).toContain("the file is open elsewhere");
  expect(screen.queryByRole("checkbox", { name: /^Keep .*x2\.flac$/ })).toBeNull();

  locked = false;
  await userEvent.click(screen.getByRole("button", { name: "Drop other copies" }));

  await toastRegion().findByRole("group", { name: "Dropped 1 copy" });
  expect(dropDuplicateCopy.mock.calls.map(([args]) => args.dropPath)).toEqual([
    "/lib/Album/x2.flac",
    "/lib/Album/x3.flac",
    "/lib/Album/x3.flac",
  ]);
});

const shared = () => ({
  ...maintenance(),
  health: {
    ...health(),
    duplicates: [],
    shared: [
      {
        path: "/lib/Album/Intro.flac",
        tracks: [
          { release: 1, artist: "Artist", album: "Album", position: "A1", title: "Intro" },
          { release: 1, artist: "Artist", album: "Album", position: "B1", title: "Outro" },
          { release: 2, artist: "Various", album: "Hits", position: "9", title: "Hit" },
        ],
      },
    ],
  },
});

it("gives a file that several tracks use to the one the user chose", async () => {
  const keepSharedFile = vi.fn(() => null);
  await scanned({ libraryMaintenance: shared, keepSharedFile });
  await openLane(/Duplicates/);
  expect(await screen.findByText(/One file for 3 tracks: A1 · Intro, B1 · Outro, 9 · Hit/)).toBeTruthy();
  await userEvent.click(screen.getByRole("button", { name: "Choose track" }));
  const keep = await screen.findByRole("button", { name: "Keep for B1 · Outro, Album" });

  const refused = answerQuestions(false);
  await userEvent.click(keep);
  const question = await refused.asked();
  expect(question).toContain("Keep this file for B1 · Outro?");
  expect(question).toContain("A1 · Intro (Artist - Album)\n9 · Hit (Various - Hits)");
  expect(question).toContain("The file is not deleted; it gets the tags of B1 · Outro.");
  expect(keepSharedFile).not.toHaveBeenCalled();

  answerQuestions(true);
  await userEvent.click(keep);
  await toastRegion().findByRole("group", { name: "Kept Intro.flac for B1 · Outro" });
  expect(keepSharedFile.mock.calls).toEqual([
    [
      {
        kept: { release: 1, position: "B1" },
        others: [
          { release: 1, position: "A1" },
          { release: 2, position: "9" },
        ],
      },
    ],
  ]);
  expect(await screen.findByText("No duplicate copies")).toBeTruthy();
});

it("keeps a shared file on the list when a track could not be cleared", async () => {
  await scanned({
    libraryMaintenance: shared,
    keepSharedFile: () => {
      throw new Error("the library drive is not connected");
    },
  });
  await openLane(/Duplicates/);
  await userEvent.click(await screen.findByRole("button", { name: "Choose track" }));
  await userEvent.click(await screen.findByRole("button", { name: "Keep for A1 · Intro, Album" }));

  expect((await toastRegion().findByRole("alert")).textContent).toContain(
    "the library drive is not connected",
  );
  expect(screen.getByRole("button", { name: "Choose track", hidden: true })).toBeTruthy();
});

it("applies the bulk plan of the scan on screen, with only the boxes left on", async () => {
  const applyLibraryMaintenance = vi.fn<(sent: Applied) => ReturnType<typeof applied>>(() => applied());
  await scanned({ libraryMaintenance: () => fullPlan("/data/this-scan.json"), applyLibraryMaintenance });
  await openPlan();

  const refused = answerQuestions(false);
  await userEvent.click(await screen.findByRole("button", { name: "Apply selected" }));
  expect(await refused.asked()).toContain("retag up to 1 files and delete 2 listed copies?");
  expect(applyLibraryMaintenance).not.toHaveBeenCalled();

  answerQuestions(true);
  await userEvent.click(screen.getByRole("button", { name: "Apply selected" }));
  await waitFor(() => {
    expect(applyLibraryMaintenance).toHaveBeenCalledWith({
      jsonPath: "/data/this-scan.json",
      options: { retag: true, deleteCopies: true, clearStaleRefs: false },
    });
  });
});

it("never deletes copies from the bulk plan when that box is off", async () => {
  const applyLibraryMaintenance = vi.fn<(sent: Applied) => ReturnType<typeof applied>>(() =>
    applied({ tagged: [], deleted: [], tagChangesLeft: 1, deletionsLeft: 2 }),
  );
  await scanned({ libraryMaintenance: () => fullPlan(), applyLibraryMaintenance });
  await openPlan();
  await userEvent.click(await screen.findByRole("checkbox", { name: "Retag files" }));
  await userEvent.click(screen.getByRole("checkbox", { name: "Delete listed copies" }));
  await userEvent.click(screen.getByRole("checkbox", { name: "Clear broken references" }));

  const { asked } = answerQuestions(true);
  await userEvent.click(screen.getByRole("button", { name: "Apply selected" }));
  expect(await asked()).toContain("Apply: clear 1 broken references?");
  expect(applyLibraryMaintenance.mock.calls).toEqual([
    [
      {
        jsonPath: "/data/maintenance.json",
        options: { retag: false, deleteCopies: false, clearStaleRefs: true },
      },
    ],
  ]);
});

it("sends what the question named, however the page changes behind the dialog", async () => {
  let answer: (yes: boolean) => void = () => undefined;
  const applyLibraryMaintenance = vi.fn<(sent: Applied) => ReturnType<typeof applied>>(() => applied());
  await scanned({ libraryMaintenance: () => fullPlan(), applyLibraryMaintenance });
  await openPlan();
  await userEvent.click(await screen.findByRole("checkbox", { name: "Delete listed copies" }));

  const { confirm } = answerQuestions(true);
  // The shell's dialog answers when the user does, and the page stays live meanwhile.
  confirm.mockReturnValue(
    new Promise((resolve) => {
      answer = resolve;
    }) as never,
  );
  const button = screen.getByRole("button", { name: "Apply selected" });
  await userEvent.click(button);
  await userEvent.click(button);
  await userEvent.click(screen.getByRole("checkbox", { name: "Delete listed copies" }));
  expect(applyLibraryMaintenance).not.toHaveBeenCalled();

  answer(true);
  await waitFor(() => {
    expect(applyLibraryMaintenance).toHaveBeenCalled();
  });
  expect(confirm).toHaveBeenCalledTimes(1);
  expect(applyLibraryMaintenance.mock.calls).toEqual([
    [
      {
        jsonPath: "/data/maintenance.json",
        options: { retag: true, deleteCopies: false, clearStaleRefs: false },
      },
    ],
  ]);
});

it("takes what a bulk apply did out of the plan and out of its lane", async () => {
  await scanned({
    libraryMaintenance: () => fullPlan(),
    applyLibraryMaintenance: () => applied({ cleared: [] }),
  });
  await openPlan();
  expect(await screen.findByText("Retag 1 file to match the catalog.")).toBeTruthy();
  await userEvent.click(screen.getByRole("button", { name: "Apply selected" }));

  expect(await screen.findByText("No tag fixes in this plan.")).toBeTruthy();
  expect(screen.getByText("No extra copies flagged for deletion.")).toBeTruthy();
  await openLane(/Names & tags/);
  await screen.findByText(/Old Name\.flac/);
  await waitFor(() => {
    expect(screen.queryByText(/Tag: Another Title/)).toBeNull();
  });
});

it("keeps the rows of a bulk apply that failed, and takes away only the ones it names", async () => {
  const at = (row: object, position: string) => ({
    ...row,
    album: `Album ${position}`,
    position,
    path: `/lib/${position}.flac`,
  });
  const [, tag] = health().rows;
  const rows = [
    ...["A1", "A2"].map((position) => at(tag ?? {}, position)),
    ...["B1", "B2", "B3"].map((position) => at(broken, position)),
  ] as ReturnType<typeof health>["rows"];
  await scanned({
    libraryMaintenance: () => ({
      ...fullPlan(),
      tagChanges: 2,
      deletions: 1,
      health: { ...health(), summary: { ...health().summary, missingFile: 3 }, rows },
    }),
    applyLibraryMaintenance: () =>
      applied({
        tagged: [{ release: 1, position: "A2" }],
        deleted: ["/lib/Album/extra.flac"],
        cleared: ["B2", "B3"].map((position) => ({ release: 1, position })),
        tagChangesLeft: 1,
        failed: ["tag /lib/A1.flac: permission denied", "clear stale B1: the file is there"],
      }),
  });
  await openPlan();
  await userEvent.click(await screen.findByRole("checkbox", { name: "Clear broken references" }));
  await userEvent.click(screen.getByRole("button", { name: "Apply selected" }));

  // The file that failed can be tried again from the plan.
  expect(await screen.findByText("Retag 1 file to match the catalog.")).toBeTruthy();
  const left = (...positions: string[]) =>
    positions.filter((position) =>
      screen.queryByRole("checkbox", { name: `Select Artist — Album ${position}` }),
    );
  await openLane(/Names & tags/);
  await waitFor(() => {
    expect(left("A1", "A2")).toEqual(["A1"]);
  });
  await openLane(/Broken files/);
  await waitFor(() => {
    expect(left("B1", "B2", "B3")).toEqual(["B1"]);
  });
  // The deleted copy was a loose file of the album too.
  await openLane(/Untracked/);
  expect(await screen.findByText("No loose files")).toBeTruthy();
});

it("starts over with a new scan: the fixed rows and the boxes of the last one are forgotten", async () => {
  let scans = 0;
  await scanned({
    libraryMaintenance: () => {
      scans += 1;
      return fullPlan(`/data/scan-${String(scans)}.json`);
    },
    renameTracks: allDone,
  });
  await openLane(/Names & tags/);
  await userEvent.click(await screen.findByRole("button", { name: "Rename" }));
  await screen.findByText(/1 fixed since the scan/);
  await openPlan();
  await userEvent.click(await screen.findByRole("checkbox", { name: "Delete listed copies" }));

  await userEvent.click(screen.getByRole("button", { name: "Scan again" }));

  await waitFor(() => {
    expect(screen.queryByText(/fixed since the scan/)).toBeNull();
  });
  expect(screen.getByRole<HTMLInputElement>("checkbox", { name: "Delete listed copies" }).checked).toBe(true);
  await openLane(/Names & tags/);
  expect(await screen.findByText(/Old Name\.flac/)).toBeTruthy();
});

it("forgets the tick of a row that its own button fixed", async () => {
  const writeTrackTags = vi.fn(() => null);
  const tagRow = (album: string) => ({
    ...health().rows[1],
    album,
    position: album,
    path: `/lib/${album}.flac`,
  });
  await scanned({
    libraryMaintenance: () => ({
      ...maintenance(),
      health: { ...health(), rows: [tagRow("First"), tagRow("Second")] } as ReturnType<typeof health>,
    }),
    writeTrackTags,
  });
  await userEvent.click(await screen.findByRole("checkbox", { name: "Select Artist — First" }));
  await userEvent.click(screen.getByRole("checkbox", { name: "Select Artist — Second" }));
  const second = screen.getByRole("checkbox", { name: "Select Artist — Second" }).closest("li");
  await userEvent.click(within(second as HTMLElement).getByRole("button", { name: "Write tag" }));
  await waitFor(() => {
    expect(screen.queryByRole("checkbox", { name: "Select Artist — Second" })).toBeNull();
  });

  expect(selectionBar().getByText(/1 selected/)).toBeTruthy();
  await userEvent.click(selectionBar().getByRole("button", { name: "Write tags" }));

  await waitFor(() => {
    expect(writeTrackTags.mock.calls).toEqual([
      [{ release: 1, position: "Second" }],
      [{ release: 1, position: "First" }],
    ]);
  });
});

const tagRow = (album: string, release: number, position: string) => ({
  ...health().rows[1],
  release,
  album,
  position,
  path: `/lib/${album}.flac`,
});

const withRows = (...rows: object[]) => ({
  ...maintenance(),
  health: { ...health(), rows } as ReturnType<typeof health>,
});

it("still offers Stop for a run the user left and came back to", async () => {
  const answers: (() => void)[] = [];
  const writeTrackTags = vi.fn(
    () =>
      new Promise<null>((resolve) => {
        answers.push(() => {
          resolve(null);
        });
      }),
  );
  const rows = ["First", "Second", "Third"].map((album) => tagRow(album, 1, album));
  const { router } = await scanned({ libraryMaintenance: () => withRows(...rows), writeTrackTags });
  await userEvent.click(await screen.findByRole("checkbox", { name: "Select every row" }));
  await userEvent.click(selectionBar().getByRole("button", { name: "Write tags" }));

  await router.push("/needs-you");
  answers[0]?.();
  await waitFor(() => {
    expect(writeTrackTags).toHaveBeenCalledTimes(2);
  });
  await router.push("/library/maintenance");
  expect(await screen.findByText("Writing tags to 1 of 3…")).toBeTruthy();
  // What was done meanwhile is not a finding any more.
  await waitFor(() => {
    expect(screen.queryByRole("checkbox", { name: "Select Artist — First" })).toBeNull();
  });

  await userEvent.click(screen.getByRole("button", { name: "Stop" }));
  answers[1]?.();
  const toast = await toastRegion().findByRole("group", { name: "2 of 3 files retagged" });
  expect(toast.textContent).toContain("Stopped before the end.");
  expect(writeTrackTags).toHaveBeenCalledTimes(2);
  expect(screen.queryByRole("button", { name: "Stop" })).toBeNull();
});

it("shows only the row it works on as busy, whatever positions other releases have", async () => {
  await scanned({
    libraryMaintenance: () => withRows(tagRow("One", 1, "A1"), tagRow("Two", 2, "A1")),
    writeTrackTags: () => new Promise<null>(() => undefined),
  });
  const buttons = await screen.findAllByRole("button", { name: "Write tag" });
  await userEvent.click(buttons[1] as HTMLElement);

  await waitFor(() => {
    expect(buttons.map((button) => button.getAttribute("aria-disabled"))).toEqual([null, "true"]);
  });
});

it("says that the last group of copies is done before it goes", async () => {
  await scanned({ dropDuplicateCopy: () => null });
  await openLane(/Duplicates/);
  const review = await screen.findByRole("button", { name: "Review copies" });
  const group = review.closest("li") as HTMLElement;
  await userEvent.click(review);
  const seen: string[] = [];
  new MutationObserver(() => {
    seen.push(group.innerHTML);
  }).observe(group, { childList: true, subtree: true });
  await userEvent.click(screen.getByRole("button", { name: "Drop other copies" }));

  expect(await screen.findByText("No duplicate copies")).toBeTruthy();
  expect(seen.some((html) => html.includes('aria-label="Done"'))).toBe(true);
});

it("keeps every file when a delete is refused", async () => {
  const deleteUntracked = vi.fn(() => null);
  await scanned({ deleteUntracked });
  await openLane(/Untracked/);

  // One row.
  const row = answerQuestions(false);
  await userEvent.click(await screen.findByRole("button", { name: "Delete" }));
  expect(await row.asked()).toContain("extra.flac");

  // The ticked rows.
  await userEvent.click(screen.getByRole("checkbox", { name: "Select every row" }));
  const ticked = answerQuestions(false);
  await userEvent.click(selectionBar().getByRole("button", { name: "Delete" }));
  expect(await ticked.asked()).toContain("Delete 1 untracked file(s)?");

  // The files picked in the folder pane.
  await openLane(/Extra in folder/);
  await userEvent.click(await screen.findByRole("button", { name: "Review files" }));
  await userEvent.click(screen.getByRole("checkbox", { name: "extra.flac" }));
  const picked = answerQuestions(false);
  await userEvent.click(screen.getByRole("button", { name: "Delete selected" }));
  expect(await picked.asked()).toContain("This cannot be undone.");
  expect(deleteUntracked).not.toHaveBeenCalled();

  answerQuestions(true);
  await userEvent.click(screen.getByRole("button", { name: "Delete selected" }));
  await waitFor(() => {
    expect(deleteUntracked.mock.calls).toEqual([[{ path: "/lib/Album/extra.flac" }]]);
  });
});

it("renames nothing when the rename is refused", async () => {
  const renameTracks = vi.fn(() => ({ done: [], failed: [], logError: null }));
  mockApp({ getSettings: () => onboarded, libraryMaintenance: () => maintenance(), renameTracks });
  await renderApp("/library/maintenance");
  await userEvent.click(await screen.findByRole("button", { name: "Scan the library" }));
  await openLane(/Names & tags/);

  const all = answerQuestions(false);
  await userEvent.click(await screen.findByRole("button", { name: "Rename all 1 file" }));
  expect(await all.asked()).toContain("Rename 1 file to their Discogs titles?");

  await userEvent.click(screen.getByRole("checkbox", { name: "Select every row" }));
  const ticked = answerQuestions(false);
  await userEvent.click(selectionBar().getByRole("button", { name: "Rename" }));
  expect(await ticked.asked()).toContain("Rename 1 file to their Discogs titles?");
  expect(renameTracks).not.toHaveBeenCalled();
});
