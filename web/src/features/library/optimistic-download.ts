import type { QueryClient, QueryKey } from "@tanstack/vue-query";

import { releaseKeys } from "@/app/queries";
import { commands, type LibraryPage, type ReleaseRow } from "@/shared/ipc";

/**
 * A release asked to download, as the backend will report it the moment the command commits: the picked tracks are
 * live transfers, so the row is Downloading and its found tracks have moved to the downloading bucket. The command
 * commits that state before it answers (and before the notice), which is what makes this an update and not a guess.
 */
const queued = (release: ReleaseRow): ReleaseRow => ({
  ...release,
  status: "transferring",
  progress: {
    ...release.progress,
    downloading: release.progress.downloading + release.progress.found,
    found: 0,
  },
});

/** Every list page before the write, so a refusal can put the row back without reading the store. */
type ListSnapshot = [QueryKey, LibraryPage | undefined][];

/**
 * Marks a row Downloading in every cached list before the command answers. Every list the row can appear in is
 * updated, not just the visible page, so switching filters or tabs cannot show the old state for a frame.
 *
 * A list read that started before the click would land after this write and put the old row back — and the row
 * would be clickable again, sending a second command. Cancel it first; `cancelQueries` reverts to the state before
 * that read, which is why the write comes after it.
 */
const queueOptimistically = (client: QueryClient, releaseId: number): ListSnapshot => {
  void client.cancelQueries({ queryKey: releaseKeys.lists() });
  const snapshot = client.getQueriesData<LibraryPage>({ queryKey: releaseKeys.lists() });
  client.setQueriesData<LibraryPage>({ queryKey: releaseKeys.lists() }, (page) => {
    if (!page?.rows.some((row) => row.id === releaseId)) {
      return page;
    }
    return { ...page, rows: page.rows.map((row) => (row.id === releaseId ? queued(row) : row)) };
  });
  return snapshot;
};

/** Puts one row back exactly as it was. Other rows keep whatever this click's burst has already written. */
const rollBackRow = (client: QueryClient, snapshot: ListSnapshot, releaseId: number): void => {
  for (const [queryKey, before] of snapshot) {
    const previous = before?.rows.find((row) => row.id === releaseId);
    if (!previous) {
      continue;
    }
    client.setQueryData<LibraryPage>(queryKey, (page) => {
      if (!page?.rows.some((row) => row.id === releaseId)) {
        return page;
      }
      return {
        ...page,
        rows: page.rows.map((row) => (row.id === releaseId ? previous : row)),
      };
    });
  }
};

/** Queues every missing track's best above-floor source; the row says Downloading in the same frame. */
export const sendDownloadBest = async (client: QueryClient, releaseId: number): Promise<void> => {
  const snapshot = queueOptimistically(client, releaseId);
  try {
    await commands.downloadBest(releaseId);
  } catch (error) {
    // A refusal commits nothing: put the row back now, then refresh what else the store shows.
    rollBackRow(client, snapshot, releaseId);
    void client.invalidateQueries({ queryKey: releaseKeys.lists() });
    throw error;
  }
};
