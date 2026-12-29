// The demos on the page must follow the app's rules: rank.rs, acquire.rs, check.rs and verified_match in search/tracks.rs.
import assert from "node:assert/strict";
import { test } from "node:test";
import { OFFERS, outcome, planDownload, rankFolders, sameLength, verdictOf } from "./public/app.js";

const all = [0, 1, 2, 3, 4, 5, 6, 7];
const folders = [{ peer: "one", tier: "flac", holds: [1] }, { peer: "low", tier: "mp3_low", holds: all }, { peer: "part", tier: "flac", holds: [0, 1, 2] }, { peer: "whole", tier: "mp3_320", holds: all }];
const peers = (floor) => rankFolders(folders, floor).map((folder) => folder.peer);
const plan = (floor) => planDownload(rankFolders(folders, floor), 8);

test("completeness beats format, and the floor comes first", () => {
  assert.deepEqual(peers("any"), ["whole", "low", "part", "one"]);
  assert.deepEqual(peers("mp3_320"), ["whole", "part", "one", "low"]);
  assert.deepEqual(peers("flac"), ["part", "one", "whole", "low"]);
});
test("one whole folder wins, otherwise a mix that never crosses the floor", () => {
  assert.ok(plan("mp3_320").every((folder) => folder.peer === "whole"));
  assert.deepEqual(plan("flac").map((folder) => folder?.peer ?? null), ["part", "part", "part", null, null, null, null, null]);
});
test("a record waits as soon as one track is missing", () => {
  assert.equal(outcome(plan("mp3_320"), { tracks: 8, folders }).waits, false);
  assert.equal(outcome(plan("flac"), { tracks: 8, folders }).waits, true);
  assert.equal(outcome([null], { tracks: 1, folders: [folders[1]] }).text, "only MP3 192, waits for you");
});
test("a file within five seconds of Discogs is the same track", () => {
  assert.deepEqual([422, 423, 428, 433, 434].map((file) => sameLength(file, 428)), [false, true, true, true, false]);
});
test("each file at the gate is caught by the check it stands for, and the last one passes", () => {
  assert.deepEqual(OFFERS.map(verdictOf), ["title", "length", "fake", "floor", null]);
});
