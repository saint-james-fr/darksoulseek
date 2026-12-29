/** Job kinds and origins, in the words the user reads. Shared by the Jobs monitor and the release page. */
const KIND_LABELS: Record<string, string> = {
  cancel_transfers: "Cancel transfers",
  cover_art: "Write cover art",
  discogs_sync: "Sync Discogs",
  fetch_release: "Fetch tracklist",
  file_track: "File track",
  release_search: "Search release",
  request_transfers: "Request transfers",
  track_search: "Search track",
};

const ORIGIN_LABELS: Record<string, string> = {
  auto: "Auto",
  background: "Background",
  mixed: "Mixed origins",
  user: "You",
};

export const jobKindLabel = (kind: string): string => {
  const known = KIND_LABELS[kind];
  if (known !== undefined) {
    return known;
  }
  const words = kind.replaceAll("_", " ");
  return words.charAt(0).toUpperCase() + words.slice(1);
};

export const jobOriginLabel = (origin: string): string => ORIGIN_LABELS[origin] ?? origin;

/** Text stored by earlier versions still carries Rust's debug form of an id: `Position("A1")`. */
export const plainIds = (text: string): string =>
  text.replaceAll(/\b(?:Position|ReleaseId|TransferId|DiscogsId)\("?([^")]*)"?\)/g, "$1");

/** Errors only the app's code can explain, matched on the words `core::jobs` and `core::store` give them. */
const PLAIN_ERRORS: readonly (readonly [RegExp, string])[] = [
  [
    /^lease expired/,
    "The app closed or froze while doing this, and no attempts are left. Start it again if you still need it.",
  ],
  [
    /^unreadable payload/,
    "This version of the app cannot read this saved job, so it did not run. Update the app.",
  ],
  [
    /panicked|^wrong payload|^unexpected value .* in |stored value|writer has stopped|read task stopped/,
    "The app hit a bug while doing this. Save a diagnostics bundle and report it.",
  ],
];

export type JobReason = { summary: string; detail: string | undefined; detailLabel: string };

/**
 * A stored job error as a person reads it: a sentence first, and the technical text (an internal error, a raw
 * request body) kept aside to be folded.
 */
export const jobReason = (error: string): JobReason => {
  const known = PLAIN_ERRORS.find(([pattern]) => pattern.test(error));
  if (known !== undefined) {
    return { summary: known[1], detail: error, detailLabel: "Technical details" };
  }
  const [sentence = "", ...body] = plainIds(error.replace(/^retry in [^:]+: /, "")).split("Request body:");
  return {
    summary: sentence.trim(),
    detail: body.length === 0 ? undefined : body.join("Request body:").trim(),
    detailLabel: "Request details",
  };
};
