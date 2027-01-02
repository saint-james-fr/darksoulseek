/**
 * `https://www.discogs.com/fr/release/123-Artist-Title` and its shorter forms, down to `/release/123`. The two optional
 * parts before `release` are the language and the artist-title slug that older links carry there.
 */
const RELEASE_LINK =
  /^(?:(?:https?:\/\/)?(?:www\.)?discogs\.com)?\/(?:[^/?#\s]+\/){0,2}release\/(\d{1,9})(?:[-/?#]\S*)?$/i;

/** The release a Discogs link names, or `null` for anything else, other Discogs pages included. */
export const discogsReleaseId = (text: string): number | null => {
  const id = RELEASE_LINK.exec(text.trim())?.[1];
  return id === undefined ? null : Number(id);
};

/** What the artist and title fields ask Discogs: the one release a link names, or the releases some words match. */
export type DiscogsQuestion = { kind: "release"; id: number } | { kind: "words"; words: string };

/** `null` when there is nothing to ask: too few words, or the address of a page that is not a release. */
export const discogsQuestion = (artist: string, title: string): DiscogsQuestion | null => {
  const id = discogsReleaseId(title);
  if (id !== null) {
    return { kind: "release", id };
  }
  const words = [artist.trim(), title.trim()].filter((part) => part !== "").join(" ");
  return words.length < 2 || /^https?:\/\//i.test(title.trim()) ? null : { kind: "words", words };
};
