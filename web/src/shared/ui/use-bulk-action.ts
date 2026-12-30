import { ref, watch } from "vue";

import { errorMessage } from "@/shared/ipc";

/** One command of a bulk action: the rows it covers, what to call them if it is refused, and the send itself. */
type BulkItem<K> = {
  keys: readonly K[];
  label: string;
  send: () => Promise<unknown>;
};

type Outcome = { tone: "status" | "alert"; text: string };

/**
 * Sends one command per item, in order. What went through is unticked; what was refused stays ticked, and the line
 * says how many of each. `scope` is the list the run belongs to: its outcome is not shown on another one.
 */
export const useBulkAction = <K>(options: {
  drop: (keys: readonly K[]) => void;
  scope: () => unknown;
  settled?: () => void;
}) => {
  const running = ref<string | null>(null);
  const outcome = ref<Outcome | null>(null);
  let generation = 0;
  watch(options.scope, () => {
    generation += 1;
    outcome.value = null;
  });

  const run = async (verb: string, items: readonly BulkItem<K>[]) => {
    if (running.value !== null || items.length === 0) {
      return;
    }
    running.value = verb;
    outcome.value = null;
    const started = generation;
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
    if (started !== generation) {
      return;
    }
    const done = items.length - refused.length;
    const [first, ...others] = refused;
    outcome.value =
      first === undefined
        ? { tone: "status", text: `${verb}: ${String(done)} done.` }
        : {
            tone: "alert",
            text: `${verb}: ${String(done)} of ${String(items.length)} done. ${first}${
              others.length === 0 ? "" : ` (and ${String(others.length)} more)`
            }`,
          };
  };

  return { run, running, outcome };
};
