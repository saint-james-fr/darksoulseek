import { screen, waitFor, within } from "@testing-library/vue";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";

import { answerQuestions } from "@/app/testing-confirm";
import { mockApp, onboarded, renderApp, toastRegion } from "@/app/testing";
import { events, openInBrowser, type ReleaseView } from "@/shared/ipc";

import { clickMenuItem, openMenu, otherView, releaseButton, view } from "./release-page-fixtures";

vi.mock("@/shared/ipc/native", () => ({ openInBrowser: vi.fn(), pickFolder: vi.fn() }));

it("applies Discogs artwork from the cover art panel", async () => {
  const applyDiscogsCoverArt = vi.fn(() => ({ embedded: 2, written: 0, skipped: 0, failed: 0 }));
  const filedView: ReleaseView = {
    ...view,
    coverUrl: "https://i.discogs.com/cover.jpg",
    libraryFolder: "/Music/Album",
    tracks: view.tracks.map((track, index) => ({ ...track, filed: index === 0 })),
  };
  mockApp({
    getSettings: () => onboarded,
    getRelease: () => filedView,
    applyDiscogsCoverArt,
    scanReleaseArtwork: () => ({
      variants: [],
      scannedTracks: 0,
      totalTracks: 1,
      catalogCoverUrl: "https://i.discogs.com/cover.jpg",
      settled: false,
    }),
  });
  const user = userEvent.setup();
  await renderApp("/release/7");

  await user.click(await screen.findByRole("button", { name: "Use Discogs cover" }));

  expect(applyDiscogsCoverArt).toHaveBeenCalledWith({ releaseId: 7 });
  const toast = await toastRegion().findByRole("group", { name: "Discogs cover applied" });
  expect(toast.textContent).toContain("Updated tags in 2 files.");
});

it("sends you to the health page scoped to this release", async () => {
  mockApp({ getSettings: () => onboarded, getRelease: () => view });
  const { router } = await renderApp("/release/7");

  await clickMenuItem("Check files");

  expect(router.currentRoute.value.name).toBe("library-maintenance");
  expect(router.currentRoute.value.query.release).toBe("7");
});

it("opens the release on Discogs in the browser", async () => {
  mockApp({ getSettings: () => onboarded, getRelease: () => view });
  await renderApp("/release/7");

  await userEvent.click(await screen.findByRole("button", { name: "Open on Discogs" }));

  expect(openInBrowser).toHaveBeenCalledWith("https://www.discogs.com/release/1001");
});

it("says why the browser did not open", async () => {
  vi.mocked(openInBrowser).mockRejectedValue(new Error("no default browser"));
  mockApp({ getSettings: () => onboarded, getRelease: () => view });
  await renderApp("/release/7");

  await userEvent.click(await screen.findByRole("button", { name: "Open on Discogs" }));

  const alert = await toastRegion().findByRole("alert");
  expect(alert.textContent).toContain("The browser did not open");
  expect(alert.textContent).toContain("no default browser");
});

it("names the action and the release when a command is refused, and forgets it on the next try", async () => {
  let refuse = true;
  mockApp({
    getSettings: () => onboarded,
    getRelease: () => view,
    skipRelease: () => {
      if (refuse) {
        throw new Error("the store is busy");
      }
      return null;
    },
  });
  await renderApp("/release/7");

  await clickMenuItem("Skip");
  const alert = await toastRegion().findByRole("alert");
  expect(alert.textContent).toContain("Could not skip Broadcast — Tender Buttons");
  expect(alert.textContent).toContain("the store is busy");

  refuse = false;
  await clickMenuItem("Skip");
  await waitFor(() => {
    expect(toastRegion().queryByRole("alert")).toBeNull();
  });
});

it("hunts and stops from the metrics tile", async () => {
  let current = view;
  const calls: string[] = [];
  mockApp({
    getRelease: () => current,
    huntRelease: ({ releaseId }) => {
      calls.push(`hunt ${String(releaseId)}`);
      return null;
    },
    stopHunt: ({ releaseId }) => {
      calls.push(`stop ${String(releaseId)}`);
      return null;
    },
  });
  await renderApp("/release/7");

  await screen.findByRole("heading", { level: 1, name: "Tender Buttons" });
  await userEvent.click(await screen.findByRole("button", { name: "Start hunting" }));
  current = { ...view, release: { ...view.release, status: "hunting", hunting: true, search: "searching" } };
  await events.notice.emit({ kind: "release_changed", release: 7 });

  expect(await screen.findByText("Searching Soulseek…")).toBeTruthy();
  await waitFor(() => {
    expect(calls).toEqual(["hunt 7"]);
  });
  await userEvent.click(await screen.findByRole("button", { name: "Stop hunting" }));
  await waitFor(() => {
    expect(calls).toEqual(["hunt 7", "stop 7"]);
  });
});

it("skips a release", async () => {
  const calls: string[] = [];
  mockApp({
    getRelease: () => ({
      ...view,
      release: { ...view.release, status: "not_hunted", hunting: false },
    }),
    skipRelease: () => {
      calls.push("skip");
      return null;
    },
  });
  await renderApp("/release/7");

  await clickMenuItem("Skip");
  expect(calls).toEqual(["skip"]);
});

it("unskips a skipped release and hunts it", async () => {
  const calls: string[] = [];
  mockApp({
    getRelease: () => ({
      ...view,
      release: { ...view.release, status: "nothing_wanted", hunting: false },
      primary: { kind: "unskip", label: "Unskip & hunt" },
    }),
    unskipRelease: () => {
      calls.push("unskip");
      return null;
    },
  });
  await renderApp("/release/7");

  await userEvent.click(await screen.findByRole("button", { name: "Unskip & hunt" }));
  expect(calls).toEqual(["unskip"]);
});

it("has no hero hunt when tracks are still missing but hunt is on the metrics tile", async () => {
  mockApp({
    getRelease: () => ({
      ...view,
      release: { ...view.release, status: "not_hunted", hunting: false },
    }),
  });
  await renderApp("/release/7");

  await screen.findByRole("heading", { level: 1, name: "Tender Buttons" });
  expect(releaseButton("Hunt")).toBeNull();
  expect(screen.getByRole("button", { name: "Start hunting" })).toBeTruthy();
});

it("offers no hunt when nothing wanted is missing", async () => {
  mockApp({
    getRelease: () => ({
      ...view,
      tracks: view.tracks.map((track) => ({ ...track, filed: true })),
      release: { ...view.release, status: "complete" },
    }),
  });
  await renderApp("/release/7");

  await screen.findByRole("heading", { level: 1, name: "Tender Buttons" });
  expect(releaseButton("Hunt")).toBeNull();
  // The engine refuses a hunt with nothing to look for, so the tile that would start one is gone too.
  expect(screen.queryByRole("button", { name: "Start hunting" })).toBeNull();
  expect(screen.queryByText("Hunt to find folders")).toBeNull();
});

it("offers to cancel while a download runs, and only then", async () => {
  const cancelTransfers = vi.fn(() => null);
  let current: ReleaseView = view;
  mockApp({ getSettings: () => onboarded, getRelease: () => current, cancelTransfers });
  await renderApp("/release/7");

  // `view` has no active transfers, so there is nothing to cancel.
  expect(await screen.findByRole("heading", { level: 1, name: "Tender Buttons" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Cancel downloads" })).toBeNull();

  current = {
    ...view,
    activeTransfers: [
      {
        position: "A2",
        peer: "vinyl-keeper",
        state: { kind: "requested" },
        bytesPerSecond: null,
        expectedSize: null,
      },
    ],
    primary: { kind: "cancel", label: "Cancel downloads" },
  };
  await events.notice.emit({ kind: "release_changed", release: 7 });

  // It takes the hero's action slot without the accent fill: stopping is available, not recommended.
  const cancelButton = await screen.findByRole("button", { name: "Cancel downloads" });
  expect(cancelButton.dataset.variant).toBe("default");
  const menu = await openMenu();
  expect(within(menu).queryByRole("menuitem", { name: "Cancel downloads" })).toBeNull();
  await userEvent.click(cancelButton);
  expect(cancelTransfers).toHaveBeenCalledWith({ releaseId: 7 });
});

it("offers no re-pick on a collection release, which is the one Discogs says it is", async () => {
  mockApp({ getSettings: () => onboarded, getRelease: () => view });
  await renderApp("/release/7");

  await screen.findByRole("heading", { level: 1, name: "Tender Buttons" });
  const menu = await openMenu();
  expect(within(menu).queryByRole("menuitem", { name: "Not the release you meant?" })).toBeNull();
  expect(within(menu).queryByRole("menuitem", { name: "Enrich with Discogs" })).toBeNull();
});

it("offers to re-pick a release that came from a manual search", async () => {
  mockApp({ getSettings: () => onboarded, getRelease: () => otherView });
  await renderApp("/release/7");

  // There is no automatic panel any more: the picker opens from the menu.
  expect(screen.queryByRole("heading", { name: "Not the release you meant?" })).toBeNull();
  await clickMenuItem("Not the release you meant?");

  expect(await screen.findByRole("heading", { name: "Not the release you meant?" })).toBeTruthy();
});

it("re-picks another pressing and reloads the release", async () => {
  const searchDiscogs = vi.fn(() => [
    {
      discogs: 2002,
      artist: "Broadcast",
      title: "Work and Non Work (reissue)",
      year: 1997,
      label: "Warp Records",
      format: "CD",
      catalogNumber: null,
      thumbUrl: null,
    },
  ]);
  const repickManualRelease = vi.fn(() => 7);
  const getRelease = vi.fn(() => otherView);
  mockApp({
    getSettings: () => onboarded,
    getRelease,
    searchDiscogs,
    repickManualRelease,
  });
  await renderApp("/release/7");

  await clickMenuItem("Not the release you meant?");
  // The box starts with what the release is called, so the user does not have to retype it.
  const box: HTMLInputElement = screen.getByRole("textbox", { name: "Artist and title" });
  expect(box.value).toBe("Broadcast Tender Buttons");
  await userEvent.click(screen.getByRole("button", { name: "Search" }));

  const alternatives = await screen.findByRole("list", { name: "Other releases" });
  await userEvent.click(within(alternatives).getByRole("button", { name: /Work and Non Work \(reissue\)/ }));

  expect(repickManualRelease).toHaveBeenCalledWith({ release: 7, discogsRelease: 2002 });
  // The page reloads the release, since its catalog and tracklist are now another pressing's.
  await waitFor(() => {
    expect(getRelease).toHaveBeenCalledTimes(2);
  });
  const toast = await toastRegion().findByRole("group", { name: "Release changed" });
  expect(toast.textContent).toContain("Broadcast — Work and Non Work (reissue)");
});

it("enriches an unlinked Other release from the menu", async () => {
  const unlinked: ReleaseView = { ...otherView, discogsUrl: null };
  const searchDiscogs = vi.fn(() => [
    {
      discogs: 2001,
      artist: "Broadcast",
      title: "Work and Non Work",
      year: 1997,
      label: "Warp Records",
      format: "CD",
      catalogNumber: null,
      thumbUrl: null,
    },
  ]);
  const applyDiscogsMetadata = vi.fn(() => 1);
  mockApp({
    getSettings: () => onboarded,
    getRelease: () => unlinked,
    searchDiscogs,
    applyDiscogsMetadata,
  });
  await renderApp("/release/7");

  // No lookup on open: the panel appears only when the menu item is used.
  expect(screen.queryByRole("heading", { name: "Enrich with Discogs" })).toBeNull();
  await clickMenuItem("Enrich with Discogs");
  expect(await screen.findByRole("heading", { name: "Enrich with Discogs" })).toBeTruthy();
  expect(searchDiscogs).not.toHaveBeenCalled();

  await userEvent.click(screen.getByRole("button", { name: "Search" }));
  expect(searchDiscogs).toHaveBeenCalledWith({ query: "Broadcast Tender Buttons", limit: 10 });
  const alternatives = await screen.findByRole("list", { name: "Other releases" });
  await userEvent.click(within(alternatives).getByRole("button", { name: /Work and Non Work/ }));

  expect(applyDiscogsMetadata).toHaveBeenCalledWith({ release: 7, discogsRelease: 2001 });
  const toast = await toastRegion().findByRole("group", { name: "Metadata applied" });
  expect(toast.textContent).toContain("Retagged 1 file.");
  expect(screen.queryByRole("heading", { name: "Enrich with Discogs" })).toBeNull();
});

it("says why a pick that is already in the library was not kept here", async () => {
  const repickManualRelease = vi.fn(() => {
    throw new Error("That release is already in your library (release 3).");
  });
  mockApp({
    getSettings: () => onboarded,
    getRelease: () => otherView,
    searchDiscogs: () => [
      {
        discogs: 2001,
        artist: "Broadcast",
        title: "Work and Non Work",
        year: 1997,
        label: null,
        format: null,
        catalogNumber: null,
        thumbUrl: null,
      },
    ],
    repickManualRelease,
  });
  await renderApp("/release/7");

  await clickMenuItem("Not the release you meant?");
  await userEvent.click(screen.getByRole("button", { name: "Search" }));
  const alternatives = await screen.findByRole("list", { name: "Other releases" });
  await userEvent.click(within(alternatives).getByRole("button", { name: /Work and Non Work/ }));

  const alert = await toastRegion().findByRole("alert");
  expect(alert.textContent).toContain("Could not change the release Broadcast — Tender Buttons stands for");
  expect(alert.textContent).toContain("That release is already in your library (release 3).");
});

it("removes a release only after the user confirms, then returns to the list", async () => {
  const removeRelease = vi.fn(() => null);
  const { confirm, asked } = answerQuestions(false);
  try {
    mockApp({ getSettings: () => onboarded, getRelease: () => view, removeRelease });
    const { router } = await renderApp("/release/7");

    await clickMenuItem("Remove from the app");
    await asked();
    expect(removeRelease).not.toHaveBeenCalled();
    expect(router.currentRoute.value.name).toBe("release");

    confirm.mockReturnValue(true);
    await clickMenuItem("Remove from the app");
    await waitFor(() => {
      expect(removeRelease).toHaveBeenCalledWith({ releaseId: 7 });
      expect(router.currentRoute.value.name).toBe("library");
    });
    const toast = await toastRegion().findByRole("group", { name: "Removed from the app" });
    expect(toast.textContent).toContain("Broadcast — Tender Buttons");
  } finally {
    confirm.mockRestore();
  }
});

/** The track row's own menu: primary action stays visible, the rest live behind the ellipsis. */
const clickRowMenuItem = async (position: string, title: string, item: string) => {
  await userEvent.click(
    await screen.findByRole("button", { name: `More actions for ${position} — ${title}` }),
  );
  await userEvent.click(screen.getByRole("menuitem", { name: item }));
};

it("deletes one filed row from the library after confirming", async () => {
  const deleteFiledTrack = vi.fn(() => true);
  const { confirm, asked } = answerQuestions(false);
  try {
    mockApp({ getSettings: () => onboarded, getRelease: () => view, deleteFiledTrack });
    await renderApp("/release/7");

    await clickRowMenuItem("A1", "Michael A Grammar", "Delete file from library");
    expect(await asked()).toContain("If another track uses this file, it stays.");
    expect(deleteFiledTrack).not.toHaveBeenCalled();

    confirm.mockReturnValue(true);
    await clickRowMenuItem("A1", "Michael A Grammar", "Delete file from library");
    await waitFor(() => {
      expect(deleteFiledTrack).toHaveBeenCalledWith({ release: 7, position: "A1" });
    });
    const toast = await toastRegion().findByRole("group", { name: "Deleted the filed file" });
    expect(toast.textContent).toContain("Its path is in the deletion log.");
  } finally {
    confirm.mockRestore();
  }
});

it("says that no file was deleted when another track uses it", async () => {
  const confirm = vi.spyOn(window, "confirm").mockReturnValue(true);
  try {
    mockApp({ getSettings: () => onboarded, getRelease: () => view, deleteFiledTrack: () => false });
    await renderApp("/release/7");

    await clickRowMenuItem("A1", "Michael A Grammar", "Delete file from library");

    const toast = await toastRegion().findByRole("group", { name: "The track is missing again" });
    expect(toast.textContent).toContain("another track uses it");
  } finally {
    confirm.mockRestore();
  }
});

it("names the filed path when removing a row that has a file", async () => {
  const removeTrack = vi.fn(() => null);
  const confirm = vi.spyOn(window, "confirm").mockReturnValue(true);
  try {
    mockApp({ getSettings: () => onboarded, getRelease: () => view, removeTrack });
    await renderApp("/release/7");

    await clickRowMenuItem("A1", "Michael A Grammar", "Remove track");

    expect(confirm.mock.calls[0]?.[0]).toContain("/Music/Broadcast - Tender Buttons/A1.flac");
    await waitFor(() => {
      expect(removeTrack).toHaveBeenCalledWith({ release: 7, position: "A1" });
    });
  } finally {
    confirm.mockRestore();
  }
});

it("disables remove track while the position has a live transfer", async () => {
  const downloading: ReleaseView = {
    ...view,
    activeTransfers: [
      {
        position: "A2",
        peer: "vinyl-keeper",
        state: { kind: "in_progress", bytes: 1000 },
        bytesPerSecond: 500,
        expectedSize: 20_000_000,
      },
    ],
  };
  mockApp({ getSettings: () => onboarded, getRelease: () => downloading });
  await renderApp("/release/7");

  await userEvent.click(await screen.findByRole("button", { name: "More actions for A2 — Corporeal" }));
  const remove = screen.getByRole("menuitem", { name: /Remove track/ });

  expect((remove as HTMLButtonElement).disabled).toBe(true);
  expect(remove.getAttribute("title")).toBe("Cancel the download first");
});

it("shows the folder and the count in the global delete confirm, and a no deletes nothing", async () => {
  const deleteReleaseFiles = vi.fn(() => 1);
  const { confirm, asked } = answerQuestions(false);
  try {
    mockApp({ getSettings: () => onboarded, getRelease: () => view, deleteReleaseFiles });
    await renderApp("/release/7");

    await clickMenuItem("Delete library files");

    const copy = await asked();
    expect(deleteReleaseFiles).not.toHaveBeenCalled();
    expect(copy).toContain("Permanently delete 1 file");
    expect(copy).toContain("Folder: /Music/Broadcast - Tender Buttons");
    expect(copy).toContain("there is no undo");
    expect(copy).toContain("A file that another release uses stays.");
  } finally {
    confirm.mockRestore();
  }
});

it("hides delete file from library on a row with no file", async () => {
  mockApp({ getSettings: () => onboarded, getRelease: () => view });
  await renderApp("/release/7");

  await userEvent.click(await screen.findByRole("button", { name: "More actions for A2 — Corporeal" }));

  expect(screen.queryByRole("menuitem", { name: "Delete file from library" })).toBeNull();
  expect(screen.getByRole("menuitem", { name: "Remove track" })).toBeTruthy();
});

it("removes a row from the release after confirming", async () => {
  const removeTrack = vi.fn(() => null);
  const { confirm, asked } = answerQuestions(false);
  try {
    mockApp({ getSettings: () => onboarded, getRelease: () => view, removeTrack });
    await renderApp("/release/7");

    await clickRowMenuItem("B1", "Interlude", "Remove track");
    await asked();
    expect(removeTrack).not.toHaveBeenCalled();

    confirm.mockReturnValue(true);
    await clickRowMenuItem("B1", "Interlude", "Remove track");

    await waitFor(() => {
      expect(removeTrack).toHaveBeenCalledWith({ release: 7, position: "B1" });
    });
    expect(await toastRegion().findByRole("group", { name: "Track removed from the release" })).toBeTruthy();
  } finally {
    confirm.mockRestore();
  }
});

it("sends a row to manual search with its artist and title, and starts it", async () => {
  const lookupSoulseek = vi.fn(() => ({
    searchId: 1,
    query: "",
    retried: false,
    catalog: null,
    suggestions: [],
    hidden: 0,
    peers: 0,
    files: 0,
  }));
  mockApp({ getSettings: () => onboarded, getRelease: () => view, lookupSoulseek });
  const { router } = await renderApp("/release/7");

  await clickRowMenuItem("A2", "Corporeal", "Manual search");

  await waitFor(() => {
    expect(router.currentRoute.value.name).toBe("manual-search");
    expect(lookupSoulseek).toHaveBeenCalledWith({
      requestId: expect.any(String) as string,
      artist: "Broadcast",
      title: "",
      track: "Corporeal",
      discogsRelease: null,
    });
  });
});

it("deletes every filed file of a release from the hero menu", async () => {
  const deleteReleaseFiles = vi.fn(() => 1);
  const confirm = vi.spyOn(window, "confirm").mockReturnValue(true);
  try {
    mockApp({ getSettings: () => onboarded, getRelease: () => view, deleteReleaseFiles });
    await renderApp("/release/7");

    await clickMenuItem("Delete library files");

    await waitFor(() => {
      expect(deleteReleaseFiles).toHaveBeenCalledWith({ release: 7 });
    });
    const toast = await toastRegion().findByRole("group", { name: "Deleted 1 file" });
    expect(toast.textContent).toContain("Its path is in the deletion log.");
  } finally {
    confirm.mockRestore();
  }
});

it("sends the whole release to manual search", async () => {
  const lookupSoulseek = vi.fn(() => ({
    searchId: 1,
    query: "",
    retried: false,
    catalog: null,
    suggestions: [],
    hidden: 0,
    peers: 0,
    files: 0,
  }));
  mockApp({ getSettings: () => onboarded, getRelease: () => view, lookupSoulseek });
  const { router } = await renderApp("/release/7");

  await clickMenuItem("Manual search");

  await waitFor(() => {
    expect(router.currentRoute.value.name).toBe("manual-search");
    expect(lookupSoulseek).toHaveBeenCalledWith({
      requestId: expect.any(String) as string,
      artist: "Broadcast",
      title: "Tender Buttons",
      track: "",
      discogsRelease: null,
    });
  });
});

it("undoes a skip with the ticks and the hunt state from before it", async () => {
  let current: ReleaseView = { ...view, release: { ...view.release, status: "not_hunted", hunting: false } };
  const huntRelease = vi.fn(() => null);
  const undoSkip = vi.fn(() => null);
  mockApp({
    getSettings: () => onboarded,
    getRelease: () => current,
    skipRelease: () => null,
    huntRelease,
    undoSkip,
  });
  await renderApp("/release/7");

  await clickMenuItem("Skip");
  current = {
    ...current,
    release: { ...current.release, status: "nothing_wanted" },
    tracks: current.tracks.map((track) => ({ ...track, wanted: false })),
  };
  await events.notice.emit({ kind: "release_changed", release: 7 });

  const undo = await screen.findByRole("button", { name: "Undo" });
  const line = undo.closest('[role="status"]');
  expect(line?.textContent).toContain("Skipped.");
  expect(line?.textContent).not.toContain("download");
  await waitFor(() => {
    expect(document.activeElement).toBe(undo);
  });

  await userEvent.keyboard("{Enter}");
  expect(undoSkip).toHaveBeenCalledWith({
    releaseId: 7,
    wanted: ["A1", "A2"],
    hunting: false,
    paused: false,
  });
  expect(huntRelease).not.toHaveBeenCalled();

  current = view;
  await events.notice.emit({ kind: "release_changed", release: 7 });
  await waitFor(() => {
    expect(screen.queryByRole("button", { name: "Undo" })).toBeNull();
  });
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "More actions" }));
});

it("says a cancelled download will not restart", async () => {
  let current: ReleaseView = {
    ...view,
    activeTransfers: [
      {
        position: "A2",
        peer: "vinyl-keeper",
        state: { kind: "requested" },
        bytesPerSecond: null,
        expectedSize: null,
      },
    ],
  };
  mockApp({ getSettings: () => onboarded, getRelease: () => current, skipRelease: () => null });
  await renderApp("/release/7");

  await clickMenuItem("Skip");
  current = { ...view, release: { ...view.release, status: "nothing_wanted" } };
  await events.notice.emit({ kind: "release_changed", release: 7 });

  expect(await screen.findByText("Skipped. The cancelled download will not restart.")).toBeTruthy();
});
