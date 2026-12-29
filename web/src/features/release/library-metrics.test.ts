import { expect, it } from "vitest";

import { candidate, sourceFile as file } from "./release-page-fixtures";
import { libraryCounts, missingTracks, missingWithSources, sourcesTeaser } from "./library-metrics";

it("counts filed wanted tracks for the library tile", () => {
  expect(
    libraryCounts([
      { wanted: true, filed: true },
      { wanted: true, filed: false },
      { wanted: false, filed: false },
    ] as never),
  ).toEqual({ filed: 1, wanted: 2 });
});

it("says when missing tracks have no source yet", () => {
  const tracks = [
    { wanted: true, filed: false, position: "A2" },
    { wanted: true, filed: false, position: "B1" },
  ] as never;
  expect(missingWithSources({ tracks, candidates: [], activeTransfers: [] })).toBe(
    "2 missing tracks have no source yet",
  );
});

it("describes how many missing tracks have a source", () => {
  const tracks = [
    { wanted: true, filed: true, position: "A1" },
    { wanted: true, filed: false, position: "A2" },
    { wanted: true, filed: false, position: "B1" },
  ] as never;
  const candidates = [candidate({ tracks: [null, file(), null] })];
  expect(missingWithSources({ tracks, candidates, activeTransfers: [] })).toBe("1 of 2 missing have sources");
});

it("does not count a track that is already downloading as missing", () => {
  const tracks = [
    { wanted: true, filed: false, position: "A1" },
    { wanted: true, filed: false, position: "A2" },
  ] as never;
  const candidates = [candidate({ tracks: [file(), file()] })];
  const moving = (...positions: string[]) => positions.map((position) => ({ position })) as never;

  const one = { tracks, candidates, activeTransfers: moving("A1") };
  expect(missingTracks(one).map((track) => track.position)).toEqual(["A2"]);
  expect(missingWithSources(one)).toBe("1 of 1 missing has a source, 1 downloading");
  expect(missingWithSources({ ...one, activeTransfers: moving("A1", "A2") })).toBe("2 downloading");
});

it("teases top peers on the Sources tile", () => {
  expect(sourcesTeaser([candidate({ peer: "a" }), candidate({ peer: "b" }), candidate({ peer: "c" })])).toBe(
    "a · b +1",
  );
});
