import { reactive } from "vue";

import type { LookupDto, MatchDto } from "@/shared/ipc";

import { emptyFields, type ManualFields } from "./manual-search";

/** What a click on Download did, per result rank. Several downloads can run at once, so this is keyed, not global. */
export type DownloadState =
  | { status: "starting" }
  | { status: "started"; release: number }
  /** `unverified`: the refusal is about a file the matcher doubts, so the user may take the folder as it is. */
  | { status: "failed"; error: string; unverified: boolean };

export type ManualState = {
  fields: ManualFields;
  /** The Discogs release the next search is linked to, when the user picked one from the autocomplete. */
  linked: MatchDto | null;
  /** Names the running request: progress events for anything else are ignored. */
  requestId: string;
  searching: boolean;
  /**
   * The answer on screen. Kept at module scope so leaving the page — to read a release, say — and coming back does
   * not throw the results away and make the user search again.
   */
  result: LookupDto | null;
  error: string;
  /** Which result's tracklist is open, by rank. One at a time keeps the list readable. */
  expanded: number | null;
  downloads: Record<number, DownloadState>;
  /** Peers that have answered the running search. slskd 0.26 exposes no answers mid-search, only this count. */
  peers: number;
};

const fresh = (): ManualState => ({
  fields: emptyFields(),
  linked: null,
  requestId: "",
  searching: false,
  result: null,
  error: "",
  expanded: null,
  downloads: {},
  peers: 0,
});

export const manualState = reactive<ManualState>(fresh());

/**
 * Back to a page nobody has searched on, with these words in its fields. A search still running is ignored when it
 * lands. The fields object stays the same one: the page holds on to it.
 */
export const resetManualState = (fields: ManualFields = emptyFields()) => {
  Object.assign(manualState, fresh(), { fields: Object.assign(manualState.fields, fields) });
};
