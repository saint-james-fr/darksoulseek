import { ref, watch, type Ref } from "vue";

/**
 * Row density: comfortable or compact, remembered across visits.
 *
 * A display preference, so it lives in `localStorage` rather than the store: it is about this window's eye, not about
 * a page, and a setting change would cost a write and a notice for something nobody else needs to see. The same
 * reasoning as the manual search mode. One shared preference means the choice holds across every list page.
 *
 * `readDensity` is written to tolerate storage being unavailable (private mode), because a preference that cannot be
 * saved should still render the list.
 */
export type Density = "comfortable" | "compact";

const KEY = "darksoulseek.list_density";

const isDensity = (value: unknown): value is Density => value === "comfortable" || value === "compact";

const storage = (): Pick<Storage, "getItem" | "setItem"> | undefined =>
  typeof localStorage === "undefined" ? undefined : localStorage;

/** The remembered density, comfortable when nothing usable is stored. */
export const readDensity = (storage: Pick<Storage, "getItem"> | undefined): Density => {
  try {
    const stored = storage?.getItem(KEY);
    return isDensity(stored) ? stored : "comfortable";
  } catch {
    return "comfortable";
  }
};

/** Remembers the density. Storage failing is not worth failing a page over. */
export const storeDensity = (storage: Pick<Storage, "setItem"> | undefined, density: Density) => {
  try {
    storage?.setItem(KEY, density);
  } catch {
    // A density that cannot be saved is one that lasts until the window closes.
  }
};

/**
 * The tracks a list's head and rows share, for the page's root: the art's size and the gap between cells. `UiListRow`
 * sets the same two on itself; a head that hard-codes either drifts off its rows in Compact.
 */
export const densityVars = (density: Density) =>
  density === "compact"
    ? "[--cover-size:var(--size-row-compact)] [--row-gap:var(--space-sm)]"
    : "[--cover-size:var(--size-row)] [--row-gap:var(--space-md)]";

/** The page's density ref: read once at mount, saved whenever it changes. */
export const useDensity = (): Ref<Density> => {
  const density = ref<Density>(readDensity(storage()));
  watch(density, (value) => {
    storeDensity(storage(), value);
  });
  return density;
};
