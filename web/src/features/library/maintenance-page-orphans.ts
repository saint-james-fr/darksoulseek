import type { MatchDto, ScopeDto } from "@/shared/ipc";

export type OrphanInspectorState = {
  folder: string;
  paths: string[];
  artist: string;
  title: string;
  selected: MatchDto | null;
  scope: ScopeDto;
};

const guessFromFolder = (folder: string): { artist: string; title: string } => {
  const leaf = folder.split("/").filter(Boolean).at(-1) ?? folder;
  const split = leaf.indexOf(" - ");
  if (split === -1) {
    return { artist: "", title: leaf };
  }
  return { artist: leaf.slice(0, split).trim(), title: leaf.slice(split + 3).trim() };
};

export const createOrphanInspector = (folder: string, paths: string[]): OrphanInspectorState => {
  const guess = guessFromFolder(folder);
  return {
    folder,
    paths,
    artist: guess.artist,
    title: guess.title,
    selected: null,
    scope: "other",
  };
};

export const withOrphanScope = (state: OrphanInspectorState, scope: ScopeDto): OrphanInspectorState => ({
  ...state,
  scope,
});

/** Typing another title is looking for another release: the one picked before must not be adopted for it. */
export const withOrphanTitle = (state: OrphanInspectorState, title: string): OrphanInspectorState => ({
  ...state,
  title,
  selected: null,
});

export const withOrphanDiscogs = (state: OrphanInspectorState, match: MatchDto): OrphanInspectorState => ({
  ...state,
  selected: match,
  artist: match.artist,
  title: match.title,
});
