import { ref } from "vue";

import { commands } from "@/shared/ipc";
import { notify } from "@/shared/notify";

type Move = { from: string; to: string };

/**
 * The moves of the library folder that the filed paths have not followed yet, oldest first. The folder itself is
 * already saved, so saving again would find nothing to change: this list is what a second try works from. It lives
 * outside the page because the user can leave Settings between the two.
 */
// ponytail: forgotten when the app restarts; choosing the old folder and then the new one again redoes the rewrite.
export const unfinishedMoves = ref<readonly Move[]>([]);
export const rewriting = ref(false);

/** Kept apart from a plain save, which must not replace the toast that offers to try the rewrite again. */
const REWRITE_TOAST = "folders-rewrite";

const rewriteNote = (count: number): string =>
  count === 0
    ? "No filed paths needed rewriting."
    : `Rewrote ${count.toLocaleString()} filed ${count === 1 ? "path" : "paths"} to the new library folder.`;

const followMoves = async (): Promise<number> => {
  let count = 0;
  rewriting.value = true;
  try {
    // In order: after a move that failed, the paths are still where the first one found them.
    for (let [move] = unfinishedMoves.value; move !== undefined; [move] = unfinishedMoves.value) {
      count = await commands.repointLibraryRoot(move.from, move.to);
      unfinishedMoves.value = unfinishedMoves.value.slice(1);
    }
    return count;
  } finally {
    rewriting.value = false;
  }
};

/** Points the filed paths at the library folder that was just saved, and says how that ended. */
export const rewriteFiledPaths = (moved?: Move) => {
  if (moved !== undefined) {
    unfinishedMoves.value = [...unfinishedMoves.value, moved];
  }
  if (rewriting.value) {
    return;
  }
  notify.promise(
    followMoves(),
    {
      pending: "Rewriting filed paths",
      success: (count) => ({ title: "Folders saved", description: rewriteNote(count) }),
      error: {
        title: "Folders saved, but filed paths still point at the old library",
        action: {
          label: "Try again",
          run: () => {
            rewriteFiledPaths();
          },
        },
      },
    },
    { key: REWRITE_TOAST },
  );
};
