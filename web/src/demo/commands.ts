/** What the demo answers to each command of the app. A command that is missing here says so in the interface. */
import {
  events,
  type AutoView,
  type LibraryPage,
  type ListRequest,
  type NeedsYouView,
  type PaletteHitDto,
  type SuggestionDto,
} from "@/shared/ipc";
import type { mockCommands } from "@/shared/ipc/testing";
import type { LaneName } from "@/features/needs-you/lane-text";

import { coverOf, foldersFor } from "./catalog";
import { applyAll, dropDoubles, fix, renameLog, scan, scanResult } from "./library";
import {
  announce,
  cancel,
  download,
  downloadBest,
  find,
  hunt,
  inAutoScope,
  now,
  planOf,
  ranked,
  rowOf,
  statusOf,
  stop,
  transfersOf,
  viewOf,
  wake,
  world,
  type DemoRelease,
} from "./world";

type Handlers = NonNullable<Parameters<typeof mockCommands>[0]>;

const pause = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/** Runs `act` on a release that exists, and answers what most commands answer: nothing. */
const on = (id: number, act: (release: DemoRelease) => void): null => {
  const release = find(id);
  if (release) {
    act(release);
  }
  return null;
};

const settingsChanged = () => {
  void events.notice.emit({ kind: "settings_changed" });
  void events.notice.emit({ kind: "ranking_changed" });
  void events.notice.emit({ kind: "release_changed", release: 0 });
  wake();
  return world.settings;
};

/* ---- Lists ---- */

const words = (text: string) => text.toLowerCase().split(/\s+/).filter(Boolean);
const holds = (hay: string, text: string) => words(text).every((word) => hay.toLowerCase().includes(word));

const decadeOf = (release: DemoRelease) => Math.floor(release.record.year / 10) * 10;

type Filter = Exclude<keyof ListRequest, "sort" | "offset" | "limit">;

const passes = (release: DemoRelease, request: ListRequest, except?: Filter) => {
  const { record } = release;
  const letter = record.artist.charAt(0).toUpperCase();
  const checks: Record<Filter, boolean> = {
    scope: request.scope === null || record.scope === request.scope,
    status: request.status === null || statusOf(release) === request.status,
    incomplete: !request.incomplete || release.tracks.some((track) => track.wanted && track.filed === null),
    genre: request.genre === null || record.genre === request.genre,
    style: request.style === null || record.style === request.style,
    decade:
      request.decade === null || (request.decade.kind === "of" && decadeOf(release) === request.decade.start),
    letter:
      request.letter === null ||
      (request.letter.kind === "alpha"
        ? letter === request.letter.letter.toUpperCase()
        : !/[A-Z]/.test(letter)),
    text:
      request.text === null ||
      holds(`${record.artist} ${record.title} ${record.label} ${record.tracks.join(" ")}`, request.text),
  };
  return (Object.keys(checks) as Filter[]).every((name) => name === except || checks[name]);
};

const byArtist = (a: DemoRelease, b: DemoRelease) => a.record.artist.localeCompare(b.record.artist);

const orders: Record<ListRequest["sort"], (a: DemoRelease, b: DemoRelease) => number> = {
  artist: byArtist,
  artist_desc: (a, b) => byArtist(b, a),
  title: (a, b) => a.record.title.localeCompare(b.record.title),
  title_desc: (a, b) => b.record.title.localeCompare(a.record.title),
  year: (a, b) => b.record.year - a.record.year,
  year_asc: (a, b) => a.record.year - b.record.year,
  added: (a, b) => b.id - a.id,
  added_asc: (a, b) => a.id - b.id,
  finished: (a, b) => (b.finishedAt ?? 0) - (a.finishedAt ?? 0),
  finished_asc: (a, b) => (a.finishedAt ?? Infinity) - (b.finishedAt ?? Infinity),
  searched: (a, b) => (b.searchedAt ?? 0) - (a.searchedAt ?? 0),
  searched_asc: (a, b) => (a.searchedAt ?? Infinity) - (b.searchedAt ?? Infinity),
};

const count = <T>(releases: DemoRelease[], value: (release: DemoRelease) => T) => {
  const counts = new Map<T, number>();
  for (const release of releases) {
    counts.set(value(release), (counts.get(value(release)) ?? 0) + 1);
  }
  return [...counts].map(([each, total]) => ({ value: each, count: total }));
};

const matching = (request: ListRequest) =>
  world.releases.filter((release) => passes(release, request)).sort(orders[request.sort]);

const list = (request: ListRequest): LibraryPage => {
  const but = (filter: Filter) => world.releases.filter((release) => passes(release, request, filter));
  const shown = matching(request);
  return {
    rows: shown.slice(request.offset, request.offset + request.limit).map(rowOf),
    total: shown.length,
    facets: {
      scopes: count(but("scope"), (release) => release.record.scope),
      statuses: count(but("status"), statusOf),
      neverHunted: but("status").filter(
        (release) => statusOf(release) === "not_hunted" && release.tracks.every((track) => !track.filed),
      ).length,
      genres: count(but("genre"), (release) => release.record.genre),
      styles: count(but("style"), (release) => release.record.style),
      decades: count(but("decade"), decadeOf).map((each) => ({
        value: { kind: "of", start: each.value },
        count: each.count,
      })),
    },
  };
};

/* ---- What wants a look ---- */

const lanesOf = (release: DemoRelease) => {
  const lanes: { lane: LaneName; track: string | null }[] = [];
  const active = transfersOf(release).length > 0;
  if (release.searchedAt === null || !release.hunting || active) {
    return lanes;
  }
  const { leftOut, picks } = planOf(release);
  const peers = new Set(picks.map((pick) => pick.peer));
  if (peers.size > 1) {
    lanes.push({ lane: "contested", track: null });
  }
  if (release.tracks.some((track) => track.filed !== null)) {
    lanes.push({ lane: "incomplete_album", track: null });
  }
  for (const { position, why } of leftOut) {
    const index = release.tracks.findIndex((track) => track.position === position);
    const someone = release.found.some((folder) => folder.covers[index]);
    if (why === "below_floor") {
      lanes.push({ lane: "under_your_floor", track: position });
    } else if (someone) {
      lanes.push({ lane: "unverified", track: position });
    } else if ((release.tracks[index]?.misses ?? 0) >= 3) {
      lanes.push({ lane: "not_found_yet", track: position });
    }
  }
  return lanes;
};

const needsYou = (): NeedsYouView => {
  const rows = world.releases
    .map((release) => ({
      release: release.id,
      artist: release.record.artist,
      title: release.record.title,
      thumbUrl: coverOf(release.record),
      lastSearchedAt: release.searchedAt,
      lanes: lanesOf(release),
    }))
    .filter((row) => row.lanes.length > 0);
  return { rows, badge: rows.filter((row) => row.lanes.some(({ lane }) => lane !== "not_found_yet")).length };
};

/* ---- Manual search ---- */

const lookups = new Map<number, { release: DemoRelease; suggestions: SuggestionDto[] }>();

const catalogOf = ({ id, record, tracks }: DemoRelease) => ({
  discogs: id,
  artist: record.artist,
  title: record.title,
  year: record.year,
  label: record.label,
  catalogNumber: record.cat,
  format: record.format,
  thumbUrl: coverOf(record),
  tracks: tracks.map(({ position, title, seconds }) => ({ position, title, durationSeconds: seconds })),
});

const lookup: NonNullable<Handlers["lookupSoulseek"]> = async ({
  requestId,
  artist,
  title,
  track,
  discogsRelease,
}) => {
  const query = [artist, title, track].filter(Boolean).join(" ");
  const release =
    (discogsRelease === null ? undefined : find(discogsRelease)) ??
    world.releases.find(({ record }) =>
      holds(`${record.artist} ${record.title} ${record.tracks.join(" ")}`, query),
    );
  for (const peers of [3, 11, 24]) {
    await pause(450);
    void events.lookupProgress.emit({
      requestId,
      catalog: null,
      suggestions: [],
      hidden: 0,
      peers,
      files: peers * 6,
    });
  }
  await pause(300);
  const answer = { query, retried: false, hidden: 0, peers: 31, files: 188 };
  if (!release) {
    return { ...answer, searchId: 0, catalog: null, suggestions: [] };
  }
  const suggestions = foldersFor(release.record).map((folder, rank) => ({
    rank,
    peer: folder.peer,
    directory: folder.directory,
    name: folder.directory.split("\\").pop() ?? folder.directory,
    tier: folder.tier,
    check: folder.check,
    files: folder.files,
    flaggedFiles: folder.flaggedFiles,
    covered: discogsRelease === null ? null : folder.files,
    coverage: discogsRelease === null ? [] : folder.covers,
    tracks: catalogOf(release).tracks.filter((_, index) => folder.covers[index]),
    renumbered: false,
    standsAlone: false,
  }));
  const searchId = lookups.size + 1;
  lookups.set(searchId, { release, suggestions });
  return {
    ...answer,
    searchId,
    catalog: discogsRelease === null ? null : catalogOf(release),
    suggestions,
  };
};

const takeSuggestion = (searchId: number, rank: number, positions: string[] | null) => {
  const found = lookups.get(searchId);
  const suggestion = found?.suggestions[rank];
  if (!found || !suggestion) {
    throw new Error("This search is gone. Search again.");
  }
  const { release } = found;
  release.found = foldersFor(release.record);
  release.searchedAt ??= now();
  const folder = release.found.find((each) => each.peer === suggestion.peer);
  download(
    release,
    release.tracks.flatMap((track, index) => {
      const file = folder?.tracks[index];
      return file && track.filed === null && (positions === null || positions.includes(track.position))
        ? [{ position: track.position, peer: suggestion.peer, remotePath: file.path }]
        : [];
    }),
  );
  return release.id;
};

const palette = (text: string, limit: number): PaletteHitDto[] =>
  text.trim() === ""
    ? []
    : world.releases
        .flatMap((release): PaletteHitDto[] => {
          const { artist, title } = release.record;
          const base = { release: release.id, artist, title };
          return [
            ...(holds(`${artist} ${title}`, text)
              ? [{ kind: "release" as const, ...base, status: statusOf(release) }]
              : []),
            ...release.tracks
              .filter((track) => holds(track.title, text))
              .map(({ position, title: track }) => ({ kind: "track" as const, ...base, position, track })),
          ];
        })
        .slice(0, limit);

/* ---- Numbers ---- */

const statistics: NonNullable<Handlers["getStatistics"]> = () => {
  const { releases } = world;
  const having = (...statuses: ReturnType<typeof statusOf>[]) =>
    releases.filter((release) => statuses.includes(statusOf(release))).length;
  const complete = (release: DemoRelease) => statusOf(release) === "complete";
  const nothingFound = releases.filter(
    (release) => statusOf(release) === "hunting" && release.found.length === 0,
  ).length;
  return {
    accounting: {
      inLibrary: having("complete"),
      notHunted: having("not_hunted"),
      searchedNoMatch: nothingFound,
      waitingOnYou: having("candidates_found") + having("hunting") - nothingFound,
      working: having("transferring"),
      total: releases.length,
    },
    funnel: count(releases, statusOf).map((each) => ({ status: each.value, count: each.count })),
    byScope: count(releases, (release) => release.record.scope).map((each) => ({
      scope: each.value,
      count: each.count,
    })),
    filedTracks: releases.flatMap((release) => release.tracks.filter((track) => track.filed)).length,
    failedTransfers: 2,
    searched: releases.filter((release) => release.searchedAt !== null).length,
    genres: count(releases, (release) => release.record.genre).map((each) => ({
      genre: each.value,
      inLibrary: releases.filter((release) => release.record.genre === each.value && complete(release))
        .length,
      total: each.count,
    })),
    enrichment: {
      total: releases.length,
      withGenres: releases.length,
      withCover: releases.length,
      withDiscogs: releases.length,
    },
    failures: [{ reason: "The other person went offline", releases: 1 }],
  };
};

const running = () => ({
  hunts: world.releases.filter((release) => release.search !== "idle").length,
  transfers: world.releases.flatMap(transfersOf).length,
  autoSearch: world.settings.preferences.autoSearch,
  autoTransfer: world.settings.preferences.autoTransfer,
});

const autoView = (): AutoView => {
  const { autoSearch, autoTransfer, autoIncludeWantlist } = world.settings.preferences;
  const mine = world.releases.filter(inAutoScope);
  return {
    searchOn: autoSearch,
    transferOn: autoTransfer,
    includeWantlist: autoIncludeWantlist,
    paused: autoSearch || autoTransfer ? null : "both_stages_off",
    schedule: world.schedule,
    hunts: mine.filter((release) => statusOf(release) === "not_hunted").length,
    downloads: mine.filter((release) => statusOf(release) === "candidates_found").length,
  };
};

const stopEverything = (automation: boolean, downloads: boolean) => {
  const before = running();
  for (const release of world.releases) {
    if (release.search !== "idle") {
      stop(release);
    }
    if (downloads && transfersOf(release).length > 0) {
      cancel(release);
    }
  }
  if (automation) {
    world.settings.preferences.autoSearch = false;
    world.settings.preferences.autoTransfer = false;
    settingsChanged();
  }
  return {
    hunts: before.hunts,
    transfers: downloads ? before.transfers : 0,
    automationOff: automation,
    failures: [],
  };
};

const wanted = (release: DemoRelease, value: boolean, position?: string) => {
  for (const track of release.tracks) {
    if (track.filed === null && (position === undefined || track.position === position)) {
      track.wanted = value;
    }
  }
  announce(release);
};

const unfile = (release: DemoRelease, position?: string) => {
  let removed = 0;
  for (const track of release.tracks) {
    if (track.filed !== null && (position === undefined || track.position === position)) {
      track.filed = null;
      removed += 1;
    }
  }
  announce(release, true);
  return removed;
};

const batch = (rows: { release: number; position: string }[]) => ({
  done: rows.map(({ release, position }) => ({ release, position, path: fix(release, position) })),
  failed: [],
  logError: null,
});

export const demoCommands = (version: string): Handlers => ({
  listReleases: ({ request }) => list(request),
  getRelease: ({ releaseId }) => {
    const release = find(releaseId);
    return release ? viewOf(release) : null;
  },
  listActiveTransfers: () =>
    world.releases.flatMap((release) =>
      transfersOf(release).map((transfer) => ({ release: rowOf(release), transfer })),
    ),
  getNeedsYou: needsYou,
  getHandling: () =>
    world.releases.flatMap((release) =>
      release.tracks.flatMap(({ position, retry, filed }) =>
        retry === null || filed !== null
          ? []
          : [
              {
                release: release.id,
                artist: release.record.artist,
                title: release.record.title,
                thumbUrl: coverOf(release.record),
                track: position,
                attempts: retry.attempts,
                nextTryAt: retry.at,
              },
            ],
      ),
    ),

  huntRelease: ({ releaseId }) => on(releaseId, hunt),
  huntTrack: ({ releaseId }) => on(releaseId, hunt),
  searchTrackNow: ({ releaseId }) => on(releaseId, hunt),
  huntSelected: ({ releaseIds }) => {
    releaseIds.forEach((id) => on(id, hunt));
    return releaseIds.length;
  },
  huntMatching: ({ request }) => {
    const chosen = matching(request).filter((release) => statusOf(release) !== "complete");
    chosen.forEach(hunt);
    return chosen.length;
  },
  retryMatching: ({ request }) => {
    const chosen = matching(request).filter((release) => statusOf(release) !== "complete");
    chosen.forEach(hunt);
    return chosen.length;
  },
  stopHunt: ({ releaseId }) => on(releaseId, stop),
  skipRelease: ({ releaseId }) =>
    on(releaseId, (release) => {
      if (transfersOf(release).length > 0) {
        cancel(release);
      }
      // Unlike an untick, a skip takes the filed tracks too.
      release.tracks.forEach((track) => (track.wanted = false));
      stop(release);
    }),
  undoSkip: ({ releaseId, wanted: ticked, hunting }) =>
    on(releaseId, (release) => {
      release.tracks.forEach((track) => (track.wanted = ticked.includes(track.position)));
      if (hunting) {
        hunt(release);
      }
      announce(release);
    }),
  unskipRelease: ({ releaseId }) =>
    on(releaseId, (release) => {
      wanted(release, true);
      hunt(release);
    }),
  removeRelease: ({ releaseId }) => {
    world.releases = world.releases.filter((release) => release.id !== releaseId);
    void events.notice.emit({ kind: "release_changed", release: releaseId });
    return null;
  },
  setTrackWanted: ({ releaseId, position, wanted: value }) =>
    on(releaseId, (release) => {
      wanted(release, value, position);
    }),
  removeTrack: ({ release, position }) =>
    on(release, (each) => {
      each.tracks = each.tracks.filter((track) => track.position !== position);
      announce(each);
    }),

  downloadBest: ({ releaseId }) => on(releaseId, downloadBest),
  downloadPicks: ({ releaseId, picks }) =>
    on(releaseId, (release) => {
      download(release, picks);
    }),
  downloadTracks: ({ releaseId, positions }) =>
    on(releaseId, (release) => {
      download(
        release,
        planOf(release).picks.filter((pick) => positions.includes(pick.position)),
      );
    }),
  downloadBestUnverified: ({ releaseId }) =>
    on(releaseId, (release) => {
      const [best] = ranked(release);
      download(
        release,
        release.tracks.flatMap((track, index) => {
          const file = best?.tracks[index];
          return best && file ? [{ position: track.position, peer: best.peer, remotePath: file.path }] : [];
        }),
      );
    }),
  cancelTransfers: ({ releaseId }) => on(releaseId, cancel),
  cancelTransfer: ({ releaseId, position }) =>
    on(releaseId, (release) => {
      cancel(release, position);
    }),
  retryRelease: ({ releaseId }) => on(releaseId, downloadBest),

  searchDiscogs: ({ query, limit }) =>
    world.releases
      .filter(({ record }) => holds(`${record.artist} ${record.title} ${record.cat} ${record.label}`, query))
      .slice(0, limit ?? 6)
      .map((release) => catalogOf(release)),
  lookupSoulseek: lookup,
  downloadSuggestion: ({ searchId, rank, positions }) => takeSuggestion(searchId, rank, positions),
  downloadSuggestionUnverified: ({ searchId, rank }) => takeSuggestion(searchId, rank, null),
  paletteHits: ({ text, limit }) => palette(text, limit ?? 12),

  getAuto: autoView,
  runAutoPass: () => {
    wake();
    return { started: 0, paused: autoView().paused };
  },
  saveAutoScope: ({ scope }) => {
    world.settings.autoScope = scope;
    return settingsChanged();
  },
  saveSchedule: ({ schedule }) => {
    world.schedule = schedule;
    settingsChanged();
    return autoView();
  },
  getRunning: running,
  clearSearchQueue: () => stopEverything(false, false),
  cancelAllDownloads: () => stopEverything(false, true),
  stopAllAutomation: ({ cancelDownloads }) => stopEverything(true, cancelDownloads),

  libraryMaintenance: ({ release }) => scan(release),
  loadLibraryMaintenance: () => scanResult(),
  applyLibraryMaintenance: ({ options }) => applyAll(options),
  renameTrack: ({ release, position }) => fix(release, position),
  renameTracks: ({ rows }) => batch(rows),
  fileTracks: ({ rows }) => batch(rows),
  writeTrackTags: ({ release, position }) => {
    fix(release, position);
    return null;
  },
  clearStaleFiled: ({ release, position }) => {
    fix(release, position);
    return on(release, (each) => unfile(each, position));
  },
  dropDuplicateCopy: ({ release }) => {
    dropDoubles(release);
    return null;
  },
  cancelCleanup: () => undefined,
  deleteFiledTrack: ({ release, position }) => on(release, (each) => unfile(each, position)),
  deleteReleaseFiles: ({ release }) => {
    const owner = find(release);
    return owner ? unfile(owner) : 0;
  },
  listLibraryReports: () => [],
  clearLibraryReports: () => 0,
  readLibraryReport: () => "# Library report\n\nThis is the demo: no file was touched.\n",
  readLibraryPathLog: renameLog,
  checkTracklist: ({ release }) => {
    const tracks = find(release)?.tracks.length ?? 0;
    return {
      stored: tracks,
      discogs: tracks,
      positionsMatch: true,
      titlesMatch: true,
      onlyInStore: [],
      onlyOnDiscogs: [],
    };
  },
  refreshTracklist: () => null,
  scanReleaseArtwork: ({ releaseId }) => {
    const release = find(releaseId);
    return {
      variants: [],
      scannedTracks: 0,
      totalTracks: 0,
      catalogCoverUrl: release ? coverOf(release.record) : null,
      settled: true,
    };
  },

  getSettings: () => world.settings,
  savePreferences: ({ preferences }) => {
    world.settings.preferences = preferences;
    return settingsChanged();
  },
  saveFolders: ({ folders }) => {
    world.settings.folders = folders;
    return settingsChanged();
  },
  syncDiscogs: () => settingsChanged(),
  getEngineStatus: () => ({
    ready: true,
    severity: "ok",
    detail: "Demo: nothing is connected to Soulseek.",
    listenPort: 50300,
  }),
  getConnections: () => [
    { name: "Soulseek engine", link: "ok", detail: "Demo: nothing is connected to Soulseek." },
    { name: "Inbound port", link: "ok", detail: "Reachable from outside (port 50300)." },
    { name: "Folders", link: "ok", detail: "Downloads, incomplete and library all readable." },
  ],
  checkListenPort: () => ({ port: 50300, reachable: true, detail: "Reachable from outside (port 50300)." }),
  getAppInfo: () => ({ version, dataDir: "/data", dev: null }),
  checkForUpdate: () => ({
    status: "up_to_date",
    current: version,
    latest: version,
    notesUrl: null,
    action: null,
    detail: null,
  }),
  getLegacyStatus: () => ({ found: false, releases: 0, files: 0, hasEnv: false }),
  getStatistics: statistics,
  getDiagnostics: () => ({
    ok: true,
    checks: ["Database", "Folders", "Soulseek engine"].map((name) => ({
      id: name,
      name,
      detail: "Fine, as far as a demo can tell.",
      hint: "",
      ok: true,
    })),
  }),
  getJobs: () => ({ total: 0, failed: 0, running: 0, queued: 0, groups: [] }),
  clearFailedJobs: () => 0,
  repairRollups: () => ({ releases: 0, statuses: 0 }),
  getLive: ({ areas, level, limit }) => ({
    activity: {
      searching: world.releases.filter((release) => release.search === "searching").length,
      waiting: world.releases.filter((release) => release.search === "queued").length,
      downloading: world.releases
        .flatMap(transfersOf)
        .filter((transfer) => transfer.state.kind === "in_progress").length,
      queuedAtPeer: world.releases
        .flatMap(transfersOf)
        .filter((transfer) => transfer.state.kind === "queued_at_peer").length,
      stoppedLastHour: 0,
      peersSkipped: 0,
    },
    slots: world.releases
      .filter((release) => release.search === "searching")
      .map((release) => ({
        release: release.id,
        artist: release.record.artist,
        title: release.record.title,
        track: null,
      })),
    entries: world.log
      .filter((entry) => areas.includes(entry.area) && (level === null || entry.level === level))
      .slice(0, limit ?? 100),
  }),
});
