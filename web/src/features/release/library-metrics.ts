import type { CandidateDto, ReleaseView, TrackRow } from "@/shared/ipc";

/** Wanted tracks filed on disk — the first metric's main figure. */
export const libraryCounts = (tracks: readonly TrackRow[]) => {
  const wanted = tracks.filter((track) => track.wanted);
  const filed = wanted.filter((track) => track.filed).length;
  return { filed, wanted: wanted.length };
};

type TrackState = Pick<ReleaseView, "tracks" | "activeTransfers">;

const isMoving = (view: TrackState, track: TrackRow) =>
  view.activeTransfers.some((transfer) => transfer.position === track.position);

/**
 * The tracks still to get: wanted, not filed, and not already on their way. Every count on the release page reads
 * this one list, so the tile, the tracklist, the Sources pane and `Download 16` agree while a transfer runs.
 */
export const missingTracks = (view: TrackState) =>
  view.tracks.filter((track) => track.wanted && !track.filed && !isMoving(view, track));

/** While tracks are still missing, how many of those missing have a Soulseek source (sub-line only). */
export const missingWithSources = (view: TrackState & Pick<ReleaseView, "candidates">) => {
  const missing = missingTracks(view);
  const moving = view.tracks.filter((track) => track.wanted && !track.filed).length - missing.length;
  const downloading = moving === 0 ? undefined : `${String(moving)} downloading`;
  if (missing.length === 0) {
    return downloading;
  }
  const withSource = missing.filter((track) =>
    view.candidates.some((candidate) => (candidate.tracks[view.tracks.indexOf(track)] ?? null) !== null),
  ).length;
  const one = missing.length === 1;
  const line =
    withSource === 0
      ? `${String(missing.length)} missing ${one ? "track has" : "tracks have"} no source yet`
      : `${String(withSource)} of ${String(missing.length)} ${one ? "missing has a source" : "missing have sources"}`;
  return downloading === undefined ? line : `${line}, ${downloading}`;
};

/** One line for the Sources tile: top peers, capped. */
export const sourcesTeaser = (candidates: readonly CandidateDto[]) => {
  if (candidates.length === 0) {
    return undefined;
  }
  const peers = [...new Set(candidates.map((candidate) => candidate.peer))];
  const head = peers.slice(0, 2).join(" · ");
  const rest = peers.length - 2;
  return rest > 0 ? `${head} +${String(rest)}` : head;
};
