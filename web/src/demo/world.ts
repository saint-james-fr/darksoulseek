/**
 * The demo's world: a small collection where hunts, queues, downloads and filing really move, on a timer instead of
 * a network. The rules follow the app's (completeness, floor, format order, five-second length check), simplified.
 */
import { events, type CandidateDto, type EntryDto, type PickDto, type PlanDto } from "@/shared/ipc";
import type {
  AutoScopeDto,
  ReleaseRow,
  ReleaseView,
  ScheduleDto,
  SettingsDto,
  StatusDto,
  TransferStateDto,
} from "@/shared/ipc";
import { TIERS } from "@/shared/quality-tier";

import { coverOf, foldersFor, records, secondsOf, type DemoRecord } from "./catalog";

const TICK_MS = 500;
/** Downloads run this much faster than the speed they show: nobody visits a demo to wait. */
const HASTE = 4;
const SEARCH_SLOTS = 2;
const DOWNLOAD_SLOTS = 4;
const AUTO_RELEASES = 3;
const MINUTE = 60_000;

type Transfer = {
  peer: string;
  path: string;
  size: number;
  bytes: number;
  speed: number;
  state: "requested" | "queued" | "moving";
  since: number;
};

type DemoTrack = {
  position: string;
  title: string;
  seconds: number;
  wanted: boolean;
  filed: string | null;
  transfer: Transfer | null;
  misses: number;
  nextSearchAt: number | null;
  retry: { attempts: number; at: number } | null;
};

export type DemoRelease = {
  id: number;
  record: DemoRecord;
  tracks: DemoTrack[];
  hunting: boolean;
  search: ReleaseRow["search"];
  searchEndsAt: number;
  searchedAt: number | null;
  finishedAt: number | null;
  found: CandidateDto[];
  history: { at: number; what: string; line: string }[];
};

export const now = () => Date.now();

const positionOf = (index: number, count: number) => {
  const side = Math.ceil(count / 2);
  return index < side ? `A${String(index + 1)}` : `B${String(index + 1 - side)}`;
};

export const folderOf = (record: DemoRecord) => `/Music/Library/${record.artist} - ${record.title}`;

const seed = (record: DemoRecord, index: number): DemoRelease => {
  const searched = record.start !== "new";
  const missing = record.start === "hunting";
  return {
    id: index + 1,
    record,
    tracks: record.tracks.map((title, i) => ({
      position: positionOf(i, record.tracks.length),
      title,
      seconds: secondsOf(record, i),
      wanted: true,
      filed: i < record.filed ? `${folderOf(record)}/${title}.flac` : null,
      transfer: null,
      misses: missing ? 4 : 0,
      nextSearchAt: missing ? now() + 9 * 60 * MINUTE : null,
      retry: null,
    })),
    hunting: searched && record.start !== "complete",
    search: "idle",
    searchEndsAt: 0,
    searchedAt: searched ? now() - (index + 3) * 7 * MINUTE : null,
    finishedAt: record.start === "complete" ? now() - (index + 1) * 26 * 60 * MINUTE : null,
    found: searched ? foldersFor(record) : [],
    history: searched
      ? [{ at: now() - (index + 3) * 7 * MINUTE, what: "hunt_started", line: "hunting" }]
      : [],
  };
};

export const world = {
  releases: records.map(seed),
  log: [] as EntryDto[],
  schedule: {
    startMinute: 0,
    endMinute: 0,
    days: [true, true, true, true, true, true, true],
  } satisfies ScheduleDto as ScheduleDto,
  settings: {
    folders: { downloads: "/Music/Downloads", incomplete: "/Music/Incomplete", library: "/Music/Library" },
    discogsUsername: "crate-digger",
    discogsConnected: true,
    soulseekUsername: "ashen-listener",
    soulseekPasswordSet: true,
    soulseekReady: true,
    engine: { kind: "bundled" },
    externalKeySet: false,
    onboardingDone: true,
    autoScope: null,
    preferences: {
      qualityFloor: "mp3_320",
      tierOrder: [...TIERS],
      autoSearch: false,
      autoTransfer: false,
      autoIncludeWantlist: false,
      queueWaitMinutes: 5,
    },
  } satisfies SettingsDto as SettingsDto,
};

export const find = (id: number) => world.releases.find((release) => release.id === id);

/* ---- What the state says ---- */

/** The folders as the user's floor and format order rank them. */
export const ranked = (release: DemoRelease): CandidateDto[] => {
  const { qualityFloor, tierOrder } = world.settings.preferences;
  const place = (candidate: CandidateDto) => tierOrder.indexOf(candidate.tier);
  const covered = (candidate: CandidateDto) =>
    release.tracks.filter((track, i) => track.wanted && track.filed === null && candidate.covers[i]).length;
  return release.found
    .map((candidate) => ({
      ...candidate,
      belowFloor: qualityFloor !== null && place(candidate) > tierOrder.indexOf(qualityFloor),
    }))
    .sort(
      (a, b) =>
        Number(a.belowFloor) - Number(b.belowFloor) ||
        Number(a.check === "suspect") - Number(b.check === "suspect") ||
        covered(b) - covered(a) ||
        place(a) - place(b) ||
        b.uploadSpeed - a.uploadSpeed,
    );
};

/** Track by track, the best format somebody has at or above the floor. */
export const planOf = (release: DemoRelease): PlanDto => {
  const { tierOrder } = world.settings.preferences;
  const folders = ranked(release);
  const plan: PlanDto = { picks: [], leftOut: [], totalBytes: 0 };
  release.tracks.forEach((track, i) => {
    if (!track.wanted || track.filed !== null || track.transfer !== null || release.searchedAt === null) {
      return;
    }
    const holders = folders.filter((folder) => folder.verified[i] && folder.check !== "suspect");
    const best = holders
      .filter((folder) => !folder.belowFloor)
      .sort((a, b) => tierOrder.indexOf(a.tier) - tierOrder.indexOf(b.tier))[0];
    const file = best?.tracks[i];
    if (best && file) {
      plan.picks.push({
        position: track.position,
        peer: best.peer,
        directory: best.directory,
        remotePath: file.path,
        file,
        verified: true,
      });
      plan.totalBytes = (plan.totalBytes ?? 0) + (file.size ?? 0);
    } else {
      plan.leftOut.push({
        position: track.position,
        why: holders.length > 0 ? "below_floor" : "no_source",
      });
    }
  });
  return plan;
};

const missing = (release: DemoRelease) =>
  release.tracks.filter((track) => track.wanted && track.filed === null);
const moving = (release: DemoRelease) => release.tracks.filter((track) => track.transfer !== null);

export const statusOf = (release: DemoRelease): StatusDto => {
  if (release.tracks.every((track) => !track.wanted)) {
    return "nothing_wanted";
  }
  if (missing(release).length === 0) {
    return "complete";
  }
  if (moving(release).length > 0) {
    return "transferring";
  }
  if (release.hunting && planOf(release).picks.length > 0) {
    return "candidates_found";
  }
  return release.hunting ? "hunting" : "not_hunted";
};

export const rowOf = (release: DemoRelease): ReleaseRow => {
  const wanted = release.tracks.filter((track) => track.wanted).length;
  const filed = release.tracks.filter((track) => track.filed !== null).length;
  const downloading = moving(release).length;
  const found = planOf(release).picks.length;
  return {
    id: release.id,
    artist: release.record.artist,
    title: release.record.title,
    year: release.record.year,
    thumbUrl: coverOf(release.record),
    scope: release.record.scope,
    status: statusOf(release),
    hunting: release.hunting,
    search: release.search,
    wanted,
    filed,
    progress: {
      filed,
      found,
      downloading,
      remaining: Math.max(0, wanted - filed - found - downloading),
      unwanted: release.tracks.length - wanted,
    },
  };
};

const transferState = (transfer: Transfer): TransferStateDto => {
  switch (transfer.state) {
    case "requested":
      return { kind: "requested" };
    case "queued":
      return {
        kind: "queued_at_peer",
        queued_since: transfer.since,
        moves_on_at: transfer.since + world.settings.preferences.queueWaitMinutes * MINUTE,
      };
    case "moving":
      return { kind: "in_progress", bytes: Math.min(transfer.bytes, transfer.size) };
    default: {
      const unhandled: never = transfer.state;
      return unhandled;
    }
  }
};

export const transfersOf = (release: DemoRelease): ReleaseView["activeTransfers"] =>
  release.tracks.flatMap(({ position, transfer }) =>
    transfer === null
      ? []
      : [
          {
            position,
            peer: transfer.peer,
            state: transferState(transfer),
            bytesPerSecond: transfer.state === "moving" ? transfer.speed : null,
            expectedSize: transfer.size,
          },
        ],
  );

const primaryOf = (release: DemoRelease, plan: PlanDto): ReleaseView["primary"] => {
  if (statusOf(release) === "nothing_wanted") {
    return { kind: "unskip", label: "Unskip & hunt" };
  }
  if (plan.picks.length > 0) {
    return { kind: "download", label: `Download ${String(plan.picks.length)}` };
  }
  if (plan.leftOut.some((left) => left.why === "below_floor")) {
    return { kind: "take-anyway", label: "Take anyway" };
  }
  return moving(release).length > 0
    ? { kind: "cancel", label: "Cancel downloads" }
    : { kind: "none", label: "" };
};

export const viewOf = (release: DemoRelease): ReleaseView => {
  const { record } = release;
  const plan = planOf(release);
  const availability = (position: string) => {
    if (plan.picks.some((pick) => pick.position === position)) {
      return "pick" as const;
    }
    const left = plan.leftOut.find((each) => each.position === position);
    return left === undefined ? null : left.why === "below_floor" ? "below-floor" : "no-source";
  };
  return {
    release: rowOf(release),
    genres: [record.genre],
    styles: [record.style],
    label: record.label,
    catalogNumber: record.cat,
    format: record.format,
    coverUrl: coverOf(record),
    discogsUrl: "https://www.discogs.com/",
    libraryFolder: release.tracks.some((track) => track.filed !== null) ? folderOf(record) : null,
    huntPaused: false,
    tracks: release.tracks.map((track) => ({
      position: track.position,
      title: track.title,
      durationSeconds: track.seconds,
      wanted: track.wanted,
      filed: track.filed !== null,
      filedPath: track.filed,
      huntMisses: track.misses > 0 ? track.misses : null,
      nextSearchAt: track.nextSearchAt,
      retryAttempts: track.retry?.attempts ?? null,
      nextRetryAt: track.retry?.at ?? null,
      planAvailability: availability(track.position),
    })),
    candidates: missing(release).length === 0 ? [] : ranked(release),
    plan,
    lastSearch:
      release.searchedAt === null
        ? null
        : { at: release.searchedAt, query: queryOf(record), found: release.found.length },
    activeTransfers: transfersOf(release),
    timeline: release.history.map((entry) => ({ kind: "entry" as const, ...entry })),
    failures: [],
    primary: primaryOf(release, plan),
  };
};

const queryOf = (record: DemoRecord) => `${record.artist} ${record.title}`.toLowerCase();

/* ---- What happens ---- */

export const announce = (release: DemoRelease, disk = false) => {
  void events.notice.emit({ kind: "release_changed", release: release.id, library_disk: disk });
};

const note = (release: DemoRelease, area: "search" | "download" | "library", what: string, line: string) => {
  release.history.unshift({ at: now(), what, line });
  world.log.unshift({
    at: new Date().toISOString(),
    release: release.id,
    artist: release.record.artist,
    title: release.record.title,
    area,
    level: "info",
    text: line,
  });
  world.log.length = Math.min(world.log.length, 200);
};

export const hunt = (release: DemoRelease) => {
  if (missing(release).length === 0 || release.search !== "idle") {
    return;
  }
  release.hunting = true;
  release.search = "queued";
  note(release, "search", "hunt_started", "hunting");
  announce(release);
  wake();
};

export const stop = (release: DemoRelease) => {
  release.hunting = false;
  release.search = "idle";
  for (const track of release.tracks) {
    track.misses = 0;
    track.nextSearchAt = null;
  }
  announce(release);
};

export const cancel = (release: DemoRelease, position?: string) => {
  for (const track of release.tracks) {
    if (position === undefined || track.position === position) {
      track.transfer = null;
    }
  }
  note(release, "download", "transfer_canceled", "download canceled");
  announce(release);
};

export const download = (release: DemoRelease, picks: readonly PickDto[]) => {
  for (const pick of picks) {
    const track = release.tracks.find((each) => each.position === pick.position);
    const folder = release.found.find((each) => each.peer === pick.peer);
    const file = folder?.tracks.find((each) => each?.path === pick.remotePath);
    if (!track || !folder || !file || track.filed !== null || track.transfer !== null) {
      continue;
    }
    track.retry = null;
    track.transfer = {
      peer: pick.peer,
      path: pick.remotePath,
      size: file.size ?? 1,
      bytes: 0,
      speed: folder.uploadSpeed,
      state: "requested",
      since: now(),
    };
    note(release, "download", "transfer_requested", `requested ${track.position} from ${pick.peer}`);
  }
  release.hunting = true;
  announce(release);
  wake();
};

/** One folder when it holds everything that is missing, otherwise the mix of the plan. */
export const downloadBest = (release: DemoRelease) => {
  const picks = planOf(release).picks;
  const whole = ranked(release).find(
    (folder) =>
      !folder.belowFloor &&
      folder.check !== "suspect" &&
      release.tracks.every((track, i) => !track.wanted || track.filed !== null || folder.verified[i]),
  );
  download(
    release,
    picks.map((pick) => {
      const index = release.tracks.findIndex((track) => track.position === pick.position);
      const file = whole?.tracks[index];
      return whole && file ? { position: pick.position, peer: whole.peer, remotePath: file.path } : pick;
    }),
  );
};

const finishSearch = (release: DemoRelease) => {
  release.search = "idle";
  release.searchedAt = now();
  release.found = foldersFor(release.record);
  note(
    release,
    "search",
    "searched",
    `searched "${queryOf(release.record)}", ${String(release.found.length)} found`,
  );
  const unfound = new Set(
    planOf(release)
      .leftOut.filter((left) => left.why === "no_source")
      .map((left) => left.position),
  );
  for (const track of release.tracks) {
    const missed = unfound.has(track.position);
    track.misses = missed ? track.misses + 1 : 0;
    track.nextSearchAt = missed ? now() + 15 * MINUTE : null;
  }
  announce(release);
};

const advanceTransfer = (release: DemoRelease, track: DemoTrack, transfer: Transfer, busy: number) => {
  const waited = now() - transfer.since;
  switch (transfer.state) {
    case "requested": {
      const folder = release.found.find((each) => each.peer === transfer.peer);
      if (folder && !folder.freeSlot) {
        transfer.state = "queued";
        transfer.since = now();
      } else if (busy < DOWNLOAD_SLOTS && waited > TICK_MS) {
        transfer.state = "moving";
      }
      return;
    }
    case "queued": {
      // In the app this wait is five minutes; here a few seconds show the same move.
      const index = release.tracks.indexOf(track);
      const next = release.found.find((each) => each.freeSlot && each.verified[index]);
      const file = next?.tracks[index];
      if (waited > 5_000 && next && file) {
        note(release, "download", "moved_on", `${transfer.peer} kept us waiting, trying ${next.peer}`);
        track.transfer = {
          peer: next.peer,
          path: file.path,
          size: file.size ?? 1,
          bytes: 0,
          speed: next.uploadSpeed,
          state: "requested",
          since: now(),
        };
      }
      return;
    }
    case "moving": {
      transfer.bytes += transfer.speed * (TICK_MS / 1000) * HASTE * (0.75 + Math.random() * 0.5);
      if (transfer.bytes >= transfer.size) {
        const extension = transfer.path.split(".").pop() ?? "flac";
        track.filed = `${folderOf(release.record)}/${track.title}.${extension}`;
        track.transfer = null;
        note(release, "library", "filed", `filed ${track.position} ${track.title}`);
        if (missing(release).length === 0) {
          release.hunting = false;
          release.finishedAt = now();
        }
      }
      return;
    }
    default: {
      const unhandled: never = transfer.state;
      return unhandled;
    }
  }
};

/** Whether a release is one Auto may touch, by the scope the user drew. */
export const inAutoScope = ({ record }: DemoRelease) => {
  const scope: AutoScopeDto | null = world.settings.autoScope;
  if (record.scope !== "collection" && !world.settings.preferences.autoIncludeWantlist) {
    return false;
  }
  if (scope === null) {
    return true;
  }
  const text = scope.text?.toLowerCase() ?? "";
  return (
    (scope.genres.length === 0 || scope.genres.includes(record.genre)) &&
    (scope.styles.length === 0 || scope.styles.includes(record.style)) &&
    (scope.decade === null || Math.floor(record.year / 10) * 10 === scope.decade) &&
    (scope.letter === null || record.artist.toUpperCase().startsWith(scope.letter.toUpperCase())) &&
    `${record.artist} ${record.title}`.toLowerCase().includes(text)
  );
};

const insideWindow = () => {
  const { startMinute, endMinute, days } = world.schedule;
  const date = new Date();
  const minute = date.getHours() * 60 + date.getMinutes();
  const today = days[(date.getDay() + 6) % 7] === true;
  const inHours =
    startMinute === endMinute ||
    (endMinute === 0 || startMinute < endMinute
      ? minute >= startMinute && (endMinute === 0 || minute < endMinute)
      : minute >= startMinute || minute < endMinute);
  return today && inHours;
};

const autoPass = () => {
  const { autoSearch, autoTransfer } = world.settings.preferences;
  if (!insideWindow()) {
    return;
  }
  const mine = world.releases.filter(inAutoScope);
  const searching = world.releases.filter((release) => release.search !== "idle").length;
  if (autoSearch && searching < SEARCH_SLOTS) {
    const next = mine.find((release) => statusOf(release) === "not_hunted" && release.searchedAt === null);
    if (next) {
      hunt(next);
    }
  }
  const active = world.releases.filter((release) => moving(release).length > 0).length;
  if (autoTransfer && active < AUTO_RELEASES) {
    const next = mine.find((release) => statusOf(release) === "candidates_found");
    if (next) {
      downloadBest(next);
    }
  }
};

let timer: ReturnType<typeof setTimeout> | undefined;

const tick = () => {
  timer = undefined;
  autoPass();
  let searching = world.releases.filter((release) => release.search === "searching").length;
  let busy = world.releases.flatMap(moving).filter((track) => track.transfer?.state === "moving").length;
  for (const release of world.releases) {
    if (release.search === "queued" && searching < SEARCH_SLOTS) {
      release.search = "searching";
      release.searchEndsAt = now() + 1_400 + Math.random() * 1_400;
      searching += 1;
      announce(release);
    } else if (release.search === "searching" && now() >= release.searchEndsAt) {
      finishSearch(release);
    }
    const active = moving(release);
    for (const track of active) {
      if (track.transfer !== null) {
        const before = track.transfer.state;
        advanceTransfer(release, track, track.transfer, busy);
        busy += before !== "moving" && track.transfer.state === "moving" ? 1 : 0;
      }
    }
    if (active.length > 0) {
      announce(
        release,
        active.some((track) => track.filed !== null),
      );
    }
  }
  const { autoSearch, autoTransfer } = world.settings.preferences;
  const working = world.releases.some((release) => release.search !== "idle" || moving(release).length > 0);
  if (working || autoSearch || autoTransfer) {
    wake();
  }
};

/** Starts the clock if it is stopped: an idle demo does nothing at all. */
export const wake = () => {
  timer ??= setTimeout(tick, TICK_MS);
};

/** The two albums already on their way when the visitor arrives, and one track in its retry wait. */
export const begin = () => {
  for (const release of world.releases) {
    if (release.record.start === "downloading") {
      downloadBest(release);
      release.tracks.forEach((track, i) => {
        if (track.transfer !== null) {
          track.transfer.state = "moving";
          track.transfer.bytes = track.transfer.size * ((i * 0.23) % 0.7);
          track.transfer.speed /= 3;
        }
      });
      const last = release.tracks.at(-1);
      if (last && release.record.slug === "small-engines") {
        last.transfer = null;
        last.retry = { attempts: 2, at: now() + 47 * MINUTE };
      }
    }
  }
  wake();
};
