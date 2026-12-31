import { useMutation, useQueryClient } from "@tanstack/vue-query";
import { computed, onBeforeUnmount, shallowRef } from "vue";

import { autoQuery, settingsQuery } from "@/app/queries";
import { failureToast } from "@/shared/failure-toast";

/** How long an edit settles before it saves itself. */
const SETTLE_MS = 350;

const same = (one: unknown, other: unknown) => JSON.stringify(one) === JSON.stringify(other);

/**
 * An editor with no Save button: an edit settles, then saves itself, and leaving the page saves it at once.
 *
 * `draft` is the edit until the store has it, and the stored value the rest of the time. A reply or a refetch that
 * lands in between describes an older edit, so it never replaces the one on screen; a refused edit stays there too.
 */
export const useAutosave = <Value extends object>(
  stored: () => Value | undefined,
  send: (value: Value) => Promise<unknown>,
  failure: { key: string; title: string },
) => {
  const client = useQueryClient();
  const edited = shallowRef<Value>();
  let timer: ReturnType<typeof setTimeout> | undefined;

  const save = useMutation({
    // One at a time, so the last edit is also the last one the store hears about.
    scope: { id: failure.key },
    mutationFn: send,
    ...failureToast<Value>(() => failure),
    onSuccess: async (_reply, sent) => {
      await Promise.all([
        client.invalidateQueries({ queryKey: settingsQuery.queryKey }),
        client.invalidateQueries({ queryKey: autoQuery.queryKey }),
      ]);
      if (same(edited.value, sent)) {
        edited.value = undefined;
      }
    },
  });

  const flush = () => {
    clearTimeout(timer);
    const value = edited.value;
    if (value === undefined) {
      return;
    }
    // What the store will hold once every save already sent has landed.
    const saving = save.isPending.value;
    if (!same(value, saving ? save.variables.value : stored())) {
      save.mutate(value);
    } else if (!saving) {
      edited.value = undefined;
    }
  };

  onBeforeUnmount(flush);

  return {
    draft: computed(() => edited.value ?? stored()),
    edit: (value: Value) => {
      edited.value = value;
      clearTimeout(timer);
      timer = setTimeout(flush, SETTLE_MS);
    },
  };
};
