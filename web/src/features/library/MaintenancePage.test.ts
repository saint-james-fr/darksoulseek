import { screen, waitFor, within } from "@testing-library/vue";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";

import { mockApp, onboarded, renderApp, toastRegion } from "@/app/testing";
import { type BatchRowDto, pickSavePath } from "@/shared/ipc";

vi.mock("@/shared/ipc/native", () => ({
  openInBrowser: vi.fn(),
  pickFolder: vi.fn(),
  pickSavePath: vi.fn(),
}));

const health = () => ({
  summary: {
    filed: 10,
    agree: 8,
    nameWrong: 1,
    titleWrong: 0,
    tagWrong: 1,
    noTitleTag: 0,
    disagree: 0,
    missingFile: 0,
    unreadable: 0,
  },
  rows: [
    {
      release: 1,
      artist: "Artist",
      album: "Album",
      position: "A1",
      stored: "Paper Girl",
      tagTitle: "Paper Girl",
      tagTrack: "A1",
      file: "Old Name.flac",
      path: "/lib/Album/Old Name.flac",
      class: "name_wrong",
    },
    {
      release: 1,
      artist: "Artist",
      album: "Album",
      position: "A2",
      stored: "Paper Girl",
      tagTitle: "Another Title",
      tagTrack: "A2",
      file: "Paper Girl.flac",
      path: "/lib/Album/Paper Girl.flac",
      class: "tag_wrong",
    },
  ],
  missingOnDisk: [{ release: 1, position: "A3", title: "Three", path: "/lib/Album/03 Three.flac" }],
  untracked: [{ release: 1, folder: "/lib/Album", path: "/lib/Album/extra.flac" }],
  extraCopies: [
    {
      release: 1,
      folder: "/lib/Album",
      indexed: 3,
      onDisk: 10,
      untracked: 7,
      untrackedPaths: ["/lib/Album/extra.flac"],
    },
  ],
  duplicates: [
    {
      release: 1,
      title: "Paper Girl",
      copies: 2,
      creditedVariant: false,
      copyPaths: [
        { position: "A1", path: "/lib/Album/a.flac" },
        { position: "A1", path: "/lib/Album/b.flac" },
      ],
    },
  ],
  orphanFolders: [],
  deleteLogPath: "/tmp/library-deletes.tsv",
  renameLogPath: "/tmp/library-renames.tsv",
  thumbs: [],
});

const maintenance = () => ({
  health: health(),
  tagChanges: 0,
  deletions: 0,
  reportPath: "/data/maintenance.md",
  jsonPath: "/data/maintenance.json",
  canceled: false,
});

const openLane = async (name: string | RegExp) => {
  await userEvent.click(await screen.findByRole("link", { name }));
};

it("hydrates from the latest maintenance report without scanning", async () => {
  const loadLibraryMaintenance = vi.fn(() => maintenance());
  const libraryMaintenance = vi.fn(() => maintenance());
  const listLibraryReports = vi.fn(() => [
    {
      id: "maintenance-1",
      kind: "maintenance",
      at: 1,
      markdown: "/data/maintenance.md",
      json: "/data/maintenance.json",
      markdownBytes: 10,
      jsonBytes: 10,
    },
  ]);
  mockApp({ getSettings: () => onboarded, loadLibraryMaintenance, libraryMaintenance, listLibraryReports });
  await renderApp("/library/maintenance");

  await openLane(/Names & tags/);
  expect(loadLibraryMaintenance).toHaveBeenCalledWith({ jsonPath: null });
  expect(libraryMaintenance).not.toHaveBeenCalled();
});

it("stop scan calls cancelCleanup and keeps the hydrated session", async () => {
  const prior = maintenance();
  let resolveScan: ((value: ReturnType<typeof maintenance>) => void) | undefined;
  const libraryMaintenance = vi.fn(
    () =>
      new Promise<ReturnType<typeof maintenance>>((resolve) => {
        resolveScan = resolve;
      }),
  );
  const cancelCleanup = vi.fn();
  const loadLibraryMaintenance = vi.fn(() => prior);
  const listLibraryReports = vi.fn(() => [
    {
      id: "maintenance-1",
      kind: "maintenance",
      at: 1,
      markdown: "/data/maintenance.md",
      json: "/data/maintenance.json",
      markdownBytes: 10,
      jsonBytes: 10,
    },
  ]);
  mockApp({
    getSettings: () => onboarded,
    loadLibraryMaintenance,
    libraryMaintenance,
    listLibraryReports,
    cancelCleanup,
  });
  await renderApp("/library/maintenance");
  await openLane(/Names & tags/);

  await userEvent.click(await screen.findByRole("button", { name: "Scan again" }));
  await userEvent.click(await screen.findByRole("button", { name: "Stop" }));
  expect(cancelCleanup).toHaveBeenCalled();

  resolveScan?.({ ...prior, canceled: true });
  await waitFor(() => {
    expect(screen.queryByRole("button", { name: "Stop" })).toBeNull();
  });
  expect(await screen.findByText(/Old Name\.flac/)).toBeTruthy();
});

it("scans, then renames a name and writes a tag", async () => {
  const libraryMaintenance = vi.fn(() => maintenance());
  const renameTrack = vi.fn(() => "/lib/Album/Paper Girl.flac");
  const writeTrackTags = vi.fn(() => null);
  mockApp({ getSettings: () => onboarded, libraryMaintenance, renameTrack, writeTrackTags });
  await renderApp("/library/maintenance");

  expect(libraryMaintenance).not.toHaveBeenCalled();
  await userEvent.click(await screen.findByRole("button", { name: "Scan the library" }));
  await openLane(/Names & tags/);
  expect(await screen.findByText(/Old Name\.flac/)).toBeTruthy();

  await userEvent.click(screen.getByRole("button", { name: "Rename" }));
  expect(renameTrack).toHaveBeenCalledWith({ release: 1, position: "A1" });
  expect(await screen.findByRole("status", { name: "Done" })).toBeTruthy();
  await waitFor(() => {
    expect(screen.queryByText(/Old Name\.flac/)).toBeNull();
  });
  expect(libraryMaintenance).toHaveBeenCalledTimes(1);

  await userEvent.click(await screen.findByRole("button", { name: "Write tag" }));
  expect(writeTrackTags).toHaveBeenCalledWith({ release: 1, position: "A2" });
  await waitFor(() => {
    expect(screen.queryByRole("button", { name: "Write tag" })).toBeNull();
  });
  expect(libraryMaintenance).toHaveBeenCalledTimes(1);

  await openLane(/Duplicates/);
  const copies = await screen.findByRole("list", { name: /Duplicate copies/ });
  expect(within(copies).getByText("Paper Girl")).toBeTruthy();
  expect(copies.textContent).toContain("2 copies");
});

it("scoped route scans on mount and does not full-hub hydrate", async () => {
  const loadLibraryMaintenance = vi.fn(() => maintenance());
  const libraryMaintenance = vi.fn(() => maintenance());
  mockApp({ getSettings: () => onboarded, loadLibraryMaintenance, libraryMaintenance });
  await renderApp("/library/maintenance?release=1");

  expect(libraryMaintenance).toHaveBeenCalledWith({ release: 1 });
  expect(loadLibraryMaintenance).not.toHaveBeenCalled();
});

it("scans one release when the release page links here, and widens on request", async () => {
  const libraryMaintenance = vi.fn(() => maintenance());
  mockApp({ getSettings: () => onboarded, libraryMaintenance });
  await renderApp("/library/maintenance?release=1");

  expect(libraryMaintenance).toHaveBeenCalledWith({ release: 1 });
  await openLane(/Names & tags/);
  expect(await screen.findByText(/Old Name\.flac/)).toBeTruthy();
  expect(screen.getByText(/Showing one release/)).toBeTruthy();

  await userEvent.click(screen.getByRole("button", { name: "Scan the library" }));
  expect(libraryMaintenance).toHaveBeenLastCalledWith({ release: null });
});

it("renames every name mismatch in one go, and never rescans for it", async () => {
  const libraryMaintenance = vi.fn(() => maintenance());
  const renameTracks = vi.fn((args: { rows: BatchRowDto[] }) => ({
    done: args.rows.map((row) => ({
      release: row.release,
      position: row.position,
      path: "/lib/Album/Paper Girl.flac",
    })),
    failed: [],
    logError: null,
  }));
  vi.spyOn(window, "confirm").mockReturnValue(true);
  mockApp({ getSettings: () => onboarded, libraryMaintenance, renameTracks });
  await renderApp("/library/maintenance");

  await userEvent.click(await screen.findByRole("button", { name: "Scan the library" }));
  await openLane(/Names & tags/);
  await screen.findByText(/Old Name\.flac/);
  await userEvent.click(screen.getByRole("button", { name: "Rename all 1 file" }));

  expect(renameTracks).toHaveBeenCalledWith({
    rows: [{ release: 1, position: "A1", path: "/lib/Album/Old Name.flac" }],
  });
  expect(screen.queryByText(/Old Name\.flac/)).toBeNull();
  expect(libraryMaintenance).toHaveBeenCalledTimes(1);
  expect(await toastRegion().findByRole("group", { name: "1 file renamed" })).toBeTruthy();
});

it("clears a broken filed path and removes the row without rescanning", async () => {
  const broken = {
    release: 1,
    artist: "Artist",
    album: "Album",
    position: "A2",
    stored: "Ghost",
    tagTitle: "",
    tagTrack: "A2",
    file: "Ghost.flac",
    path: "/lib/Album/Ghost.flac",
    class: "missing_file",
  };
  const libraryMaintenance = vi.fn(() => ({
    ...maintenance(),
    health: {
      ...health(),
      summary: { ...health().summary, missingFile: 1 },
      rows: [...health().rows, broken],
    },
  }));
  const clearStaleFiled = vi.fn(() => null);
  mockApp({ getSettings: () => onboarded, libraryMaintenance, clearStaleFiled });
  await renderApp("/library/maintenance");

  await userEvent.click(await screen.findByRole("button", { name: "Scan the library" }));
  await openLane(/Broken files/);
  await userEvent.click(await screen.findByRole("button", { name: "Clear reference" }));
  expect(clearStaleFiled).toHaveBeenCalledWith({ release: 1, position: "A2" });
  expect(await screen.findByRole("status", { name: "Done" })).toBeTruthy();
  await waitFor(() => {
    expect(screen.queryByText("Ghost.flac")).toBeNull();
  });
});

it("files a missing-on-disk file and deletes an untracked one", async () => {
  const libraryMaintenance = vi.fn(() => maintenance());
  const fileLocalFile = vi.fn(() => null);
  const deleteUntracked = vi.fn(() => null);
  vi.spyOn(window, "confirm").mockReturnValue(true);
  mockApp({ getSettings: () => onboarded, libraryMaintenance, fileLocalFile, deleteUntracked });
  await renderApp("/library/maintenance");

  await userEvent.click(await screen.findByRole("button", { name: "Scan the library" }));
  await openLane(/Rescue missing/);
  await userEvent.click(await screen.findByRole("button", { name: "Link to catalog" }));
  expect(fileLocalFile).toHaveBeenCalledWith({
    release: 1,
    position: "A3",
    path: "/lib/Album/03 Three.flac",
  });

  await openLane(/Untracked/);
  await userEvent.click(screen.getByRole("button", { name: "Delete" }));
  expect(deleteUntracked).toHaveBeenCalledWith({ path: "/lib/Album/extra.flac" });
});

it("checks the tracklist against Discogs and refreshes it", async () => {
  const libraryMaintenance = vi.fn(() => maintenance());
  const checkTracklist = vi.fn(() => ({
    stored: 12,
    discogs: 6,
    positionsMatch: false,
    titlesMatch: false,
    onlyInStore: ["1", "3", "5"],
    onlyOnDiscogs: ["A1", "A2", "A3"],
  }));
  const refreshTracklist = vi.fn(() => null);
  mockApp({ getSettings: () => onboarded, libraryMaintenance, checkTracklist, refreshTracklist });
  await renderApp("/library/maintenance");

  await userEvent.click(await screen.findByRole("button", { name: "Scan the library" }));
  await openLane(/Extra in folder/);
  await userEvent.click(await screen.findByRole("button", { name: "Check tracklist" }));
  expect(await screen.findByText(/Store 12 · Discogs 6/)).toBeTruthy();
  expect(checkTracklist).toHaveBeenCalledWith({ release: 1 });

  await userEvent.click(screen.getByRole("button", { name: "Refresh tracklist" }));
  expect(refreshTracklist).toHaveBeenCalledWith({ release: 1 });
  expect(await toastRegion().findByRole("group", { name: "Tracklist refreshed" })).toBeTruthy();
});

const refuse = (reason: string) => () => {
  throw new Error(reason);
};

const scanned = async (handlers: Parameters<typeof mockApp>[0]) => {
  vi.spyOn(window, "confirm").mockReturnValue(true);
  mockApp({ getSettings: () => onboarded, libraryMaintenance: () => maintenance(), ...handlers });
  const app = await renderApp("/library/maintenance");
  await userEvent.click(await screen.findByRole("button", { name: "Scan the library" }));
  await screen.findByRole("button", { name: "Scan again" });
  return app;
};

const refusal = async () => (await toastRegion().findByRole("alert")).textContent;

it("says why a tracklist could not be checked or refreshed", async () => {
  let checkWorks = false;
  await scanned({
    checkTracklist: () => {
      if (!checkWorks) {
        throw new Error("Discogs is not connected");
      }
      return {
        stored: 12,
        discogs: 6,
        positionsMatch: false,
        titlesMatch: false,
        onlyInStore: [],
        onlyOnDiscogs: [],
      };
    },
    refreshTracklist: refuse("Discogs is busy"),
  });
  await openLane(/Extra in folder/);

  await userEvent.click(await screen.findByRole("button", { name: "Check tracklist" }));
  expect(await refusal()).toContain("Could not check the tracklist of AlbumDiscogs is not connected");

  checkWorks = true;
  await userEvent.click(screen.getByRole("button", { name: "Check tracklist" }));
  await userEvent.click(await screen.findByRole("button", { name: "Refresh tracklist" }));
  expect(await refusal()).toContain("Could not refresh the tracklist of AlbumDiscogs is busy");
});

it("says why an orphan folder was not adopted, then confirms it", async () => {
  let works = false;
  await scanned({
    libraryMaintenance: () => ({
      ...maintenance(),
      health: {
        ...health(),
        orphanFolders: [
          { folder: "/lib/Broadcast - Haha Sound", paths: ["/lib/Broadcast - Haha Sound/1.flac"] },
        ],
      },
    }),
    searchDiscogs: () => [
      {
        discogs: 2001,
        artist: "Broadcast",
        title: "Haha Sound",
        year: 2003,
        label: null,
        format: null,
        catalogNumber: null,
        thumbUrl: null,
      },
    ],
    adoptOrphanFolder: () => {
      if (!works) {
        throw new Error("the folder is empty");
      }
      return { release: 7 } as never;
    },
  });
  await openLane(/Orphan/);
  await userEvent.click(await screen.findByRole("button", { name: "Map to Discogs" }));
  await userEvent.click(await screen.findByRole("option", { name: /Haha Sound/ }));

  await userEvent.click(screen.getByRole("button", { name: "Adopt folder" }));
  expect(await refusal()).toContain("Could not adopt Broadcast - Haha Soundthe folder is empty");

  works = true;
  await userEvent.click(screen.getByRole("button", { name: "Adopt folder" }));
  expect(await toastRegion().findByRole("group", { name: "Folder adopted" })).toBeTruthy();
  expect(toastRegion().queryByRole("alert")).toBeNull();
});

it("reports what dropping duplicate copies did", async () => {
  let works = false;
  await scanned({
    dropDuplicateCopy: () => {
      if (!works) {
        throw new Error("the disk is read-only");
      }
      return null;
    },
  });
  await openLane(/Duplicates/);
  await userEvent.click(await screen.findByRole("button", { name: "Review copies" }));

  await userEvent.click(screen.getByRole("button", { name: "Drop other copies" }));
  expect(await refusal()).toContain("Could not drop every other copy of Paper Girlthe disk is read-only");

  works = true;
  await userEvent.click(screen.getByRole("button", { name: "Drop other copies" }));
  expect(await toastRegion().findByRole("group", { name: "Dropped 1 copy" })).toBeTruthy();
  expect(toastRegion().queryByRole("alert")).toBeNull();
});

it("goes on after a refused row in a bulk run, counts both, and leaves the refused row ticked", async () => {
  const writeTrackTags = vi.fn(({ position }: { position: string }) => {
    if (position === "A2") {
      throw new Error("the file is open in another app");
    }
    return null;
  });
  const wrongTag = (position: string) => ({
    ...health().rows[1],
    album: `Album ${position}`,
    position,
    path: `/lib/Album/${position}.flac`,
  });
  await scanned({
    libraryMaintenance: () => ({
      ...maintenance(),
      health: { ...health(), rows: [wrongTag("A2"), wrongTag("A3"), wrongTag("A4")] } as ReturnType<
        typeof health
      >,
    }),
    writeTrackTags,
  });
  await openLane(/Names & tags/);
  await userEvent.click(await screen.findByRole("checkbox", { name: "Select every row" }));
  await userEvent.click(screen.getByRole("button", { name: "Write tags" }));

  const summary = await toastRegion().findByRole("group", { name: "2 of 3 files retagged" });
  expect(summary.textContent).toContain("A2.flac: the file is open in another app");
  expect(writeTrackTags).toHaveBeenCalledTimes(3);
  expect(screen.getByRole<HTMLInputElement>("checkbox", { name: "Select Artist — Album A2" }).checked).toBe(
    true,
  );
  expect(screen.getByText("1 selected")).toBeTruthy();
});

it("reports a refused bulk delete of untracked files", async () => {
  await scanned({ deleteUntracked: refuse("the disk is read-only") });
  await openLane(/Untracked/);
  await userEvent.click(await screen.findByRole("checkbox", { name: "Select every row" }));
  const bar = screen.getByText("1 selected").closest<HTMLElement>(".selection-bar");
  await userEvent.click(within(bar ?? document.body).getByRole("button", { name: "Delete" }));

  const alert = await refusal();
  expect(alert).toContain("0 of 1 file deleted");
  expect(alert).toContain("extra.flac: the disk is read-only");
});

it("says why a log did not open", async () => {
  await scanned({ readLibraryPathLog: refuse("the disk is gone") });
  await userEvent.click(screen.getByRole("button", { name: "Renames" }));
  expect(await refusal()).toContain("Could not open the rename logthe disk is gone");
});

it("says where a log is in the desktop app, which opens no folders", async () => {
  await scanned({});
  await userEvent.click(screen.getByRole("button", { name: "Renames" }));

  const toast = await toastRegion().findByRole("group", { name: "The rename log is on this computer" });
  expect(toast.textContent).toContain("/tmp/library-renames.tsv");
});

it("saves a copy of the scan report in the desktop app", async () => {
  vi.mocked(pickSavePath).mockResolvedValueOnce("/Users/me/scan.md");
  const saveReportCopy = vi.fn(() => "/Users/me/scan.md");
  await scanned({ saveReportCopy });
  await openLane(/Bulk/);
  await userEvent.click(await screen.findByRole("button", { name: "Save a copy" }));

  const toast = await toastRegion().findByRole("group", { name: "Report saved" });
  expect(toast.textContent).toContain("/Users/me/scan.md");
  expect(saveReportCopy).toHaveBeenCalledWith(
    expect.objectContaining({ format: "md", destination: "/Users/me/scan.md" }),
  );
});

it("tells an empty log as information, not as an error", async () => {
  await scanned({
    libraryMaintenance: () => ({ ...maintenance(), health: { ...health(), deleteLogPath: "" } }),
    readLibraryPathLog: () => "",
  });
  await userEvent.click(screen.getByRole("button", { name: "Deletions" }));

  const toast = await toastRegion().findByRole("group", { name: "Nothing has been deleted yet" });
  expect(toast.dataset.tone).toBe("info");
  expect(toastRegion().queryByRole("alert")).toBeNull();
});

it("gives Stop back when the scan could not be stopped", async () => {
  mockApp({
    getSettings: () => onboarded,
    libraryMaintenance: () => new Promise<ReturnType<typeof maintenance>>(() => undefined),
    cancelCleanup: refuse("the engine is gone"),
  });
  await renderApp("/library/maintenance");
  await userEvent.click(await screen.findByRole("button", { name: "Scan the library" }));
  await userEvent.click(await screen.findByRole("button", { name: "Stop" }));

  expect(await refusal()).toContain("Could not stop the scanthe engine is gone");
  expect(screen.getByRole("button", { name: "Stop" }).getAttribute("aria-busy")).not.toBe("true");
});

it("tells a scan that ends behind another page, and leads back", async () => {
  let finish: (value: ReturnType<typeof maintenance>) => void = () => undefined;
  mockApp({
    getSettings: () => onboarded,
    libraryMaintenance: () =>
      new Promise<ReturnType<typeof maintenance>>((resolve) => {
        finish = resolve;
      }),
  });
  const { router } = await renderApp("/library/maintenance");
  await userEvent.click(await screen.findByRole("button", { name: "Scan the library" }));
  await router.push("/needs-you");
  finish(maintenance());

  expect(await toastRegion().findByRole("group", { name: "Library scan finished" })).toBeTruthy();
  await userEvent.click(toastRegion().getByRole("button", { name: "Open Maintenance" }));
  await waitFor(() => {
    expect(router.currentRoute.value.name).toBe("library-maintenance");
  });
});

it("does not call a stopped scan finished", async () => {
  let finish: (value: ReturnType<typeof maintenance>) => void = () => undefined;
  let scans = 0;
  const { router } = await scanned({
    libraryMaintenance: () => {
      scans += 1;
      return scans === 1
        ? maintenance()
        : new Promise<ReturnType<typeof maintenance>>((resolve) => {
            finish = resolve;
          });
    },
    cancelCleanup: () => undefined,
  });
  await userEvent.click(screen.getByRole("button", { name: "Scan again" }));
  await userEvent.click(await screen.findByRole("button", { name: "Stop" }));
  await router.push("/needs-you");
  finish({ ...maintenance(), canceled: true });
  await router.push("/library/maintenance");
  await waitFor(() => {
    expect(screen.queryByRole("button", { name: "Stop" })).toBeNull();
  });

  expect(toastRegion().queryByText("Library scan finished")).toBeNull();
});

it("says what a bulk apply changed and what it could not", async () => {
  await scanned({
    libraryMaintenance: () => ({ ...maintenance(), tagChanges: 1, deletions: 2 }),
    applyLibraryMaintenance: () => ({
      releases: 1,
      tagChanges: 1,
      deletions: 2,
      reportPath: "",
      jsonPath: "",
      tagged: 1,
      deleted: 1,
      cleared: 0,
      canceled: false,
      failed: ["/lib/Album/b.flac: permission denied"],
    }),
  });
  const lanes = within(screen.getByRole("navigation", { name: "Maintenance" }));
  await userEvent.click(lanes.getByRole("link", { name: /Bulk plan/ }));
  await userEvent.click(await screen.findByRole("button", { name: "Apply selected" }));

  const toast = await toastRegion().findByRole("group", { name: "Bulk apply could not change every file" });
  expect(toast.textContent).toContain("Retagged 1, deleted 1.");
  expect(toast.textContent).toContain("/lib/Album/b.flac: permission denied");
});

it("toggles the shared row density on Maintenance and keeps the row's audit line in compact", async () => {
  const libraryMaintenance = vi.fn(() => maintenance());
  mockApp({ getSettings: () => onboarded, libraryMaintenance });
  await renderApp("/library/maintenance");

  await userEvent.click(await screen.findByRole("button", { name: "Scan the library" }));
  await openLane(/Names & tags/);
  await screen.findByText(/Old Name\.flac/);
  await userEvent.click(screen.getByRole("radio", { name: "Compact" }));

  const row = screen.getByText(/Old Name\.flac/).closest(".list-row");
  expect(row?.getAttribute("data-density")).toBe("compact");
  expect(row?.textContent).toContain("Old Name.flac");
  expect(localStorage.getItem("darksoulseek.list_density")).toBe("compact");

  // The bulk plan is a report: no rows, so no density to choose.
  await openLane(/Bulk plan/);
  await waitFor(() => {
    expect(screen.queryByRole("radiogroup", { name: "Row density" })).toBeNull();
  });
});
