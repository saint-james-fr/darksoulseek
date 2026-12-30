import { ref } from "vue";

import { type BulkWords, reportBulk } from "@/shared/bulk-outcome";
import { errorMessage } from "@/shared/ipc";

/** One command of a bulk action: the rows it covers, what to call them if it is refused, and the send itself. */
type BulkItem<K> = {
  keys: readonly K[];
  label: string;
  send: () => Promise<unknown>;
};

/**
 * Sends one command per item, in order. What went through is unticked; what was refused stays ticked, and one toast
 * says how many of each, wherever the user is by then. `running` is the verb being sent.
 */
export const useBulkAction = <K>(options: { drop: (keys: readonly K[]) => void; settled?: () => void }) => {
  const running = ref<string | null>(null);

  const run = async (verb: string, words: BulkWords, items: readonly BulkItem<K>[]) => {
    if (running.value !== null || items.length === 0) {
      return;
    }
    running.value = verb;
    const refused: string[] = [];
    for (const item of items) {
      try {
        await item.send();
        options.drop(item.keys);
      } catch (error) {
        refused.push(`${item.label}: ${errorMessage(error)}`);
      }
    }
    running.value = null;
    options.settled?.();
    reportBulk(words, items.length, refused);
  };

  return { run, running };
};
