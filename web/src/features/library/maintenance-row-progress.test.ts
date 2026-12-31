import { afterEach, expect, it, vi } from "vitest";
import { computed } from "vue";

import { health } from "./maintenance-page-fixtures";
import { createMaintenanceRows } from "./maintenance-row-progress";

afterEach(() => {
  vi.useRealTimers();
});

it("does not hide a row of a new scan because the last one was still settling it", () => {
  vi.useFakeTimers();
  const rows = createMaintenanceRows(computed(health));
  rows.completeUntrackedRow("/lib/Album/extra.flac");
  expect(rows.isRowSettling("untracked:/lib/Album/extra.flac")).toBe(true);

  rows.reset();
  vi.runAllTimers();

  expect(rows.isRowSettling("untracked:/lib/Album/extra.flac")).toBe(false);
  expect(rows.untracked.value.map((row) => row.path)).toEqual(["/lib/Album/extra.flac"]);
});
