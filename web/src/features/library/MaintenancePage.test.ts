import { screen, waitFor, within } from "@testing-library/vue";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";

import { mockApp, onboarded, renderApp, toastRegion } from "@/app/testing";
import { type BatchRowDto, pickSavePath } from "@/shared/ipc";

import { allDone, health, maintenance, openLane, scanned } from "./maintenance-page-fixtures";

vi.mock("@/shared/ipc/native", () => ({
  openInBrowser: vi.fn(),
  pickFolder: vi.fn(),
  pickSavePath: vi.fn(),
}));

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
  const renameTracks = vi.fn(allDone);
  const writeTrackTags = vi.fn(() => null);
  mockApp({ getSettings: () => onboarded, libraryMaintenance, renameTracks, writeTrackTags });
  await renderApp("/library/maintenance");

  expect(libraryMaintenance).not.toHaveBeenCalled();
  await userEvent.click(await screen.findByRole("button", { name: "Scan the library" }));
  await openLane(/Names & tags/);
  expect(await screen.findByText(/Old Name\.flac/)).toBeTruthy();

  await userEvent.click(screen.getByRole("button", { name: "Rename" }));
  expect(renameTracks).toHaveBeenCalledWith({
    rows: [{ release: 1, position: "A1", path: "/lib/Album/Old Name.flac" }],
  });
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
  expect(await screen.findByRole("heading", { name: "Duplicate copies" })).toBeTruthy();
  // The row, not the <ul>: tests stub TransitionGroup, which renders the tag only in the browser.
  const group = (await screen.findByRole("button", { name: "Review copies" })).closest("li");
  expect(group?.textContent).toContain("Paper Girl2 copies");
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
  const renameTracks = vi.fn(allDone);
  vi.spyOn(window, "confirm").mockReturnValue(true);
  mockApp({ getSettings: () => onboarded, libraryMaintenance, renameTracks });
  await renderApp("/library/maintenance");

  await userEvent.click(await screen.findByRole("button", { name: "Scan the library" }));
  await openLane(/Names & tags/);
  await screen.findByText(/Old Name\.flac/);
  await userEvent.click(screen.getByRole("button", { name: "Rename all 1 file" }));

  await waitFor(() => {
    expect(renameTracks).toHaveBeenCalledWith({
      rows: [{ release: 1, position: "A1", path: "/lib/Album/Old Name.flac" }],
    });
  });
  await waitFor(() => {
    expect(screen.queryByText(/Old Name\.flac/)).toBeNull();
  });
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
  const fileTracks = vi.fn(allDone);
  const deleteUntracked = vi.fn(() => null);
  vi.spyOn(window, "confirm").mockReturnValue(true);
  mockApp({ getSettings: () => onboarded, libraryMaintenance, fileTracks, deleteUntracked });
  await renderApp("/library/maintenance");

  await userEvent.click(await screen.findByRole("button", { name: "Scan the library" }));
  await openLane(/Rescue missing/);
  await userEvent.click(await screen.findByRole("button", { name: "Link to catalog" }));
  expect(fileTracks).toHaveBeenCalledWith({
    rows: [{ release: 1, position: "A3", path: "/lib/Album/03 Three.flac" }],
  });

  await openLane(/Untracked/);
  await userEvent.click(screen.getByRole("button", { name: "Delete" }));
  await waitFor(() => {
    expect(deleteUntracked).toHaveBeenCalledWith({ path: "/lib/Album/extra.flac" });
  });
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

  // Typing another title drops the release picked for the first one.
  const adopt = screen.getByRole<HTMLButtonElement>("button", { name: "Adopt folder" });
  expect(adopt.disabled).toBe(false);
  await userEvent.type(screen.getByRole("textbox", { name: "Release title" }), "s");
  expect(adopt.disabled).toBe(true);
  await userEvent.click(await screen.findByRole("option", { name: /Haha Sound/ }));

  await userEvent.click(adopt);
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

it("keeps the row a single rename or link refused, and says why", async () => {
  const no = ({ rows }: { rows: BatchRowDto[] }) => ({
    done: [],
    failed: rows.map(({ release, position }) => ({
      release,
      position,
      error: `track ${position} is already filed on another file`,
    })),
    logError: null,
  });
  await scanned({ renameTracks: no, fileTracks: no });
  await openLane(/Names & tags/);
  await userEvent.click(await screen.findByRole("button", { name: "Rename" }));
  expect(await refusal()).toContain("Could not rename Old Name.flactrack A1 is already filed");
  expect(screen.getByRole("button", { name: "Rename" })).toBeTruthy();

  await openLane(/Rescue missing/);
  await userEvent.click(await screen.findByRole("button", { name: "Link to catalog" }));
  await toastRegion().findByText("Could not link 03 Three.flac");
  expect(screen.getByRole("button", { name: "Link to catalog" })).toBeTruthy();
});

it("takes a renamed row away even when other apps could not be told", async () => {
  await scanned({ renameTracks: (sent) => ({ ...allDone(sent), logError: "the disk is full" }) });
  await openLane(/Names & tags/);
  await userEvent.click(await screen.findByRole("button", { name: "Rename" }));

  const toast = await toastRegion().findByRole("group", { name: /the rename log could not be written/ });
  expect(toast.textContent).toContain("the disk is full");
  await waitFor(() => {
    expect(screen.queryByText(/Old Name\.flac/)).toBeNull();
  });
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
  expect(screen.getByRole("button", { name: "Stop" }).getAttribute("aria-disabled")).not.toBe("true");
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
    cancelCleanup: () => null,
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
      tagged: [{ release: 1, position: "A2" }],
      deleted: ["/lib/Album/a.flac"],
      cleared: [],
      tagChangesLeft: 0,
      deletionsLeft: 1,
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

it("says once how many files another app took over, and lists none of them as broken", async () => {
  await scanned({
    getSettings: () => ({ ...onboarded, libraryHandoff: true }),
    libraryMaintenance: () => ({ ...maintenance(), handedOver: 312 }),
  });

  expect(screen.getByText(/312 files are no longer here, as expected/)).toBeTruthy();
  await openLane(/Broken files/);
  expect(await screen.findByText("Every file still in your library can be read.")).toBeTruthy();
});
