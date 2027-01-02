import type { RouteLocationRaw } from "vue-router";

/** Opens Manual search with these words in its fields and starts the search. The page reads it once, then drops it. */
export const manualSearchLink = (fields: {
  artist?: string;
  title?: string;
  track?: string;
}): RouteLocationRaw => ({ name: "manual-search", query: { ...fields, run: "1" } });
