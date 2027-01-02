import { expect, it } from "vitest";

import { discogsQuestion, discogsReleaseId } from "./discogs-question";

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
])("asks for the release %s names, whatever the artist field says", (link) => {
  expect(discogsQuestion("Broadcast", link)).toEqual({ kind: "release", id: 123456 });
});

it.each([
  "https://www.discogs.com/master/123456-Artist-Title",
  "https://www.discogs.com/artist/123456-Artist",
  "https://www.discogs.com/release/stats/123456",
  "https://www.discogs.com/release/123456abc",
  "https://example.com/release/123456",
  "https://notdiscogs.com/release/123456",
  "https://example.com/?next=https://www.discogs.com/release/123456",
])("asks nothing for %s: no release, and no words either", (link) => {
  expect(discogsReleaseId(link)).toBeNull();
  expect(discogsQuestion("Broadcast", link)).toBeNull();
});

it.each(["Tender Buttons", "123456", "AC/DC/release/1", "release 123456"])("takes %j as words", (title) => {
  expect(discogsQuestion(" Broadcast ", title)).toEqual({ kind: "words", words: `Broadcast ${title}` });
});

it("waits for two letters before it asks", () => {
  expect(discogsQuestion("", " B ")).toBeNull();
  expect(discogsQuestion("", "Br")).toEqual({ kind: "words", words: "Br" });
});
