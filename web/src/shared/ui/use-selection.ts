import { computed, shallowRef, watch } from "vue";

/**
 * The rows ticked in a list. `keys` is what the list shows now: a row that leaves it leaves the selection, so a bulk
 * action never reaches something the user cannot see. `scope` names which list that is (tab, lane, filters); changing
 * it clears the ticks, even for rows the next list shows too.
 */
export const useSelection = <K extends string | number>(keys: () => readonly K[], scope: () => unknown) => {
  const selected = shallowRef(new Set<K>());
  const clear = () => {
    selected.value = new Set();
  };
  watch(scope, clear);

  const visible = computed(keys);
  watch(visible, (shown) => {
    const kept = shown.filter((key) => selected.value.has(key));
    if (kept.length !== selected.value.size) {
      selected.value = new Set(kept);
    }
  });

  const has = (key: K) => selected.value.has(key);
  const set = (targets: readonly K[], on: boolean) => {
    const next = new Set(selected.value);
    for (const key of targets) {
      if (on) {
        next.add(key);
      } else {
        next.delete(key);
      }
    }
    selected.value = next;
  };

  return {
    size: computed(() => selected.value.size),
    has,
    clear,
    toggle: (key: K, on: boolean) => {
      set([key], on);
    },
    drop: (targets: readonly K[]) => {
      set(targets, false);
    },
    all: computed(() => visible.value.length > 0 && visible.value.every((key) => has(key))),
    some: computed(() => visible.value.some(has) && !visible.value.every(has)),
    toggleAll: (on: boolean) => {
      set(visible.value, on);
    },
  };
};
