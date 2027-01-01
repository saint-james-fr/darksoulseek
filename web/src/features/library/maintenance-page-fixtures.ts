import { screen } from "@testing-library/vue";
import userEvent from "@testing-library/user-event";
import { vi } from "vitest";

import { mockApp, onboarded, renderApp } from "@/app/testing";
import type { BatchResultDto, BatchRowDto } from "@/shared/ipc";

/** One finding in each lane, all in release 1. */
export const health = () => ({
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

export const maintenance = () => ({
  health: health(),
  tagChanges: 0,
  deletions: 0,
  reportPath: "/data/maintenance.md",
  jsonPath: "/data/maintenance.json",
  canceled: false,
  handedOver: 0,
});

/** Answers a rename or a link of every row it is sent. */
export const allDone = ({ rows }: { rows: BatchRowDto[] }): BatchResultDto => ({
  done: rows,
  failed: [],
  logError: null,
});

export const openLane = async (name: string | RegExp) => {
  await userEvent.click(await screen.findByRole("link", { name }));
};

/** The page after a scan, with a user who answers yes to every question. */
export const scanned = async (handlers: Parameters<typeof mockApp>[0]) => {
  vi.spyOn(window, "confirm").mockReturnValue(true);
  mockApp({ getSettings: () => onboarded, libraryMaintenance: () => maintenance(), ...handlers });
  const app = await renderApp("/library/maintenance");
  await userEvent.click(await screen.findByRole("button", { name: "Scan the library" }));
  await screen.findByRole("button", { name: "Scan again" });
  return app;
};
