import { expect, it } from "vitest";

import { discogsMatchLine } from "./discogs-match-line";

const match = {
  discogs: 2001,
  artist: "Broadcast",
  title: "Tender Buttons",
  year: 2005,
  label: "Warp",
  format: "2×LP",
  catalogNumber: "WARP 123",
  thumbUrl: null,
};

it("writes a Discogs hit with its format, without empty parts", () => {
  expect(discogsMatchLine(match)).toBe("2005 · Warp · WARP 123 · 2×LP");
  expect(discogsMatchLine({ ...match, year: null, label: "", catalogNumber: null })).toBe("2×LP");
});
