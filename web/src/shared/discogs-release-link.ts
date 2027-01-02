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

/** An address rather than words: a release link in any of its forms, or any other web page. */
export const isWebLink = (text: string): boolean =>
  /^https?:\/\//i.test(text.trim()) || discogsReleaseId(text) !== null;
