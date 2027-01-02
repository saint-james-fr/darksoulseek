import { expect, it } from "vitest";

import { discogsReleaseId, isWebLink } from "./discogs-release-link";

it.each([
  "https://www.discogs.com/release/123456-Artist-Title",
  "https://www.discogs.com/fr/release/123456-Artist-Title",
  "https://www.discogs.com/pt_BR/release/123456-Artist-Title",
  "http://discogs.com/release/123456",
  "www.discogs.com/de/release/123456/",
  "https://www.discogs.com/release/123456-Artist-Title?ev=rr#tracklist",
  "https://www.discogs.com/Artist-Title/release/123456",
  "/release/123456",
  "  https://www.discogs.com/release/123456-Bj%C3%B6rk-Début\n",
])("reads the release id of %s", (link) => {
  expect(discogsReleaseId(link)).toBe(123456);
  expect(isWebLink(link)).toBe(true);
});

it.each([
  "https://www.discogs.com/master/123456-Artist-Title",
  "https://www.discogs.com/artist/123456-Artist",
  "https://www.discogs.com/release/stats/123456",
  "https://www.discogs.com/release/123456abc",
  "https://example.com/release/123456",
  "https://notdiscogs.com/release/123456",
  "https://example.com/?next=https://www.discogs.com/release/123456",
])("finds no release in %s, which is still a link", (link) => {
  expect(discogsReleaseId(link)).toBeNull();
  expect(isWebLink(link)).toBe(true);
});

it.each(["", "Tender Buttons", "123456", "AC/DC/release/1", "release 123456"])(
  "takes %j as words",
  (words) => {
    expect(discogsReleaseId(words)).toBeNull();
    expect(isWebLink(words)).toBe(false);
  },
);
