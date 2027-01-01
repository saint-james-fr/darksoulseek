/**
 * Dev-only fixtures for the audit harness that would otherwise keep growing `audit.ts`: the cover-art compare lanes,
 * the Discogs link popover, Skip with its Undo, the jobs that failed inside the app, and a first launch. Kept out of
 * the page fixtures so the harness entry stays under the file-size gate.
 */
import {
  events,
  type MaintenanceDto,
  type MatchDto,
  type ReleaseView,
  type UpdateCheckDto,
} from "@/shared/ipc";

/** Skip, Unskip and Undo move one flag per release, so the page's "Skipped. Undo" line can be audited. */
const skipped = new Set<number>();

const setSkipped = (releaseId: number, value: boolean) => {
  if (value) {
    skipped.add(releaseId);
  } else {
    skipped.delete(releaseId);
  }
  void events.notice.emit({ kind: "release_changed", release: releaseId });
  return null;
};

export const asSkipped = (view: ReleaseView): ReleaseView =>
  skipped.has(view.release.id)
    ? {
        ...view,
        release: { ...view.release, status: "nothing_wanted", hunting: false },
        tracks: view.tracks.map((track) => ({ ...track, wanted: false })),
        activeTransfers: [],
        primary: { kind: "unskip", label: "Unskip & hunt" },
      }
    : view;

/** Two on-disk covers, so the artwork compare lanes have something to judge (and to tap through). */
const artSvg = (fill: string, letter: string) =>
  btoa(
    `<svg xmlns="http://www.w3.org/2000/svg" width="400" height="400"><rect width="400" height="400" fill="${fill}"/><text x="200" y="250" font-size="180" text-anchor="middle" fill="#fff" font-family="sans-serif">${letter}</text></svg>`,
  );

export const extraFixtures = {
  // `#/setup?audit-onboarding=import` finds an old library that has none of the accounts.
  importLegacy: () => ({
    releases: 214,
    skipped: 0,
    guessedTracks: 1890,
    unreadableFiles: 0,
    settings: [],
    secrets: [],
    folders: 0,
    envFound: true,
  }),
  getLegacyStatus: () => ({
    found: location.hash.includes("audit-onboarding=import"),
    releases: 214,
    files: 1903,
    hasEnv: true,
  }),
  // Add `?audit-update=desktop` or `=container` to any route for the update mark and its panel.
  checkForUpdate: (): UpdateCheckDto => {
    const channel = /audit-update=(desktop|container)/.exec(location.hash)?.[1];
    const releases = "https://github.com/saint-james-fr/darksoulseek/releases";
    return {
      status: channel === undefined ? "up_to_date" : "available",
      current: "0.1.0",
      latest: channel === undefined ? "0.1.0" : "0.2.0",
      notesUrl: `${releases}/tag/v0.2.0`,
      action:
        channel === "container"
          ? {
              kind: "show_pull",
              image: "ghcr.io/saint-james-fr/darksoulseek:0.2.0",
              compose_hint: "docker compose pull && docker compose up -d",
            }
          : { kind: "open_url", url: `${releases}/latest` },
      detail: null,
    };
  },
  skipRelease: ({ releaseId }: { releaseId: number }) => setSkipped(releaseId, true),
  undoSkip: ({ releaseId }: { releaseId: number }) => setSkipped(releaseId, false),
  unskipRelease: ({ releaseId }: { releaseId: number }) => setSkipped(releaseId, false),
  scanReleaseArtwork: () => ({
    variants: [
      {
        fingerprint: "cover-cover-jpg",
        thumbBase64: artSvg("#3b6ea5", "A"),
        previewBase64: artSvg("#3b6ea5", "A"),
        mime: "image/svg+xml",
        width: 1200,
        height: 1200,
        sources: ["cover_jpg" as const],
        positions: ["A1", "A2"],
      },
      {
        fingerprint: "cover-embedded",
        thumbBase64: artSvg("#a5643b", "B"),
        previewBase64: artSvg("#a5643b", "B"),
        mime: "image/svg+xml",
        width: 600,
        height: 600,
        sources: ["embedded" as const],
        positions: ["A3"],
      },
    ],
    scannedTracks: 19,
    totalTracks: 19,
    catalogCoverUrl: null,
    settled: false,
  }),
  applyDiscogsCoverArt: () => ({ embedded: 0, written: 19, skipped: 0, failed: 0 }),
  applyOnDiskArtworkVariant: () => ({ embedded: 19, written: 1, skipped: 0, failed: 0 }),
  // One Discogs match, so the title field's link popover can be judged at phone width.
  searchDiscogs: (): MatchDto[] => [
    {
      discogs: 7,
      artist: "Broadcast",
      title: "Tender Buttons",
      year: 2005,
      label: "Warp Records",
      format: 'Vinyl, 12", EP',
      catalogNumber: "WARP123",
      thumbUrl: null,
    },
  ],
};

const brokenJob = (
  kind: string,
  release: number | null,
  releaseArtist: string | null,
  releaseTitle: string | null,
  lastError: string,
  lastAttemptAt: number,
) => ({
  state: "failed",
  severity: "error",
  kind,
  origin: "auto",
  release,
  releaseArtist,
  releaseTitle,
  count: 1,
  attempts: 3,
  maxAttempts: 3,
  lastError,
  lastAttemptAt,
  runAfter: 0,
});

/** Errors only the app's code can explain, as the backend stores them, so the Jobs page's sentences can be judged. */
export const internalFailures = [
  brokenJob(
    "file_track",
    9,
    "Stereolab",
    "Dots and Loops",
    "lease expired on the last attempt",
    1_796_072_800_000,
  ),
  brokenJob(
    "release_search",
    7,
    "Moodymann",
    "Silentintroduction",
    "unreadable payload: missing field `release` at line 1 column 24",
    1_796_072_700_000,
  ),
  brokenJob(
    "discogs_sync",
    null,
    null,
    null,
    'panicked: task 42 panicked with message "index out of bounds"',
    1_796_072_600_000,
  ),
];

/** The settings of a first launch. */
export const nothingSaved = {
  folders: null,
  discogsConnected: false,
  discogsUsername: null,
  soulseekUsername: null,
  soulseekPasswordSet: false,
  soulseekReady: false,
};

/**
 * One complete maintenance scan, so the audit can judge every lane — the shared row's compact variant, its pick slot,
 * and the page-owned column grids — without a daemon or a real library.
 */
export const maintenanceView: MaintenanceDto = {
  health: {
    summary: {
      filed: 40,
      agree: 34,
      nameWrong: 2,
      titleWrong: 1,
      tagWrong: 1,
      noTitleTag: 0,
      disagree: 0,
      missingFile: 1,
      unreadable: 1,
    },
    rows: [
      {
        release: 1,
        artist: "Broadcast",
        album: "Tender Buttons",
        position: "A1",
        stored: "Paper Girl",
        tagTitle: "Paper Girl",
        tagTrack: "A1",
        file: "01 Paper Girl.flac",
        path: "/music/library/Broadcast/Tender Buttons/01 Paper Girl.flac",
        class: "name_wrong",
      },
      {
        release: 1,
        artist: "Broadcast",
        album: "Tender Buttons",
        position: "A2",
        stored: "Black Cat",
        tagTitle: "Black Cat (Reprise)",
        tagTrack: "A2",
        file: "02 Microscopic.flac",
        path: "/music/library/Broadcast/Tender Buttons/02 Black Cat.flac",
        class: "tag_wrong",
      },
      {
        release: 2,
        artist: "Stereolab",
        album: "Dots and Loops",
        position: "B1",
        stored: "Rainbo Conversation",
        tagTitle: "Rainbo Conversation",
        tagTrack: "B1",
        file: "07 Rainbo Conversation.flac",
        path: "/music/library/Stereolab/Dots and Loops/07 Rainbo Conversation.flac",
        class: "title_wrong",
      },
      {
        release: 2,
        artist: "Stereolab",
        album: "Dots and Loops",
        position: "B2",
        stored: "Refractions in the Plastic Pulse",
        tagTitle: null,
        tagTrack: null,
        file: "08 Refractions in the Plastic Pulse.flac",
        path: "/music/library/Stereolab/Dots and Loops/08 Refractions in the Plastic Pulse.flac",
        class: "missing_file",
      },
      {
        release: 3,
        artist: "Burial",
        album: "Untrue",
        position: "A1",
        stored: "Archangel",
        tagTitle: "Archangel",
        tagTrack: "A1",
        file: "01 Archangel.flac",
        path: "/music/library/Burial/Untrue/01 Archangel.flac",
        class: "unreadable",
      },
    ],
    missingOnDisk: [
      {
        release: 3,
        position: "A2",
        title: "Near Dark",
        path: "/music/library/Burial/Untrue/02 Near Dark.flac",
      },
    ],
    untracked: [
      {
        release: 2,
        folder: "/music/library/Stereolab/Dots and Loops",
        path: "/music/library/Stereolab/Dots and Loops/09 Outtake.flac",
      },
    ],
    extraCopies: [
      {
        release: 2,
        folder: "/music/library/Stereolab/Dots and Loops",
        indexed: 8,
        onDisk: 10,
        untracked: 2,
        untrackedPaths: ["/music/library/Stereolab/Dots and Loops/09 Outtake.flac"],
      },
    ],
    duplicates: [
      {
        release: 3,
        title: "Etched Headplate",
        copies: 2,
        creditedVariant: false,
        copyPaths: [
          { position: "B1", path: "/music/library/Burial/Untrue/07 Etched Headplate.flac" },
          { position: "B1", path: "/music/library/Burial/Untrue/07 Etched Headplate (1).flac" },
        ],
      },
    ],
    shared: [
      {
        path: "/music/library/Burial/Untrue/Untitled.flac",
        tracks: [
          { release: 3, artist: "Burial", album: "Untrue", position: "A1", title: "Untitled" },
          { release: 3, artist: "Burial", album: "Untrue", position: "D2", title: "Untitled" },
        ],
      },
    ],
    orphanFolders: [
      {
        folder: "/music/library/Unfiled/Broadcast - Tender Buttons [rip]",
        paths: ["/music/library/Unfiled/Broadcast - Tender Buttons [rip]/01.flac"],
      },
    ],
    deleteLogPath: "/tmp/library-deletes.tsv",
    renameLogPath: "/tmp/library-renames.tsv",
    thumbs: [],
  },
  tagChanges: 2,
  deletions: 1,
  reportPath: "/tmp/maintenance.md",
  jsonPath: "/tmp/maintenance.json",
  canceled: false,
  handedOver: 0,
};
