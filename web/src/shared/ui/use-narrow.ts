import { onBeforeUnmount, ref } from "vue";

/** Below `--breakpoint-shell`: for a phone layout that is different markup, not only different CSS. */
export const useNarrow = () => {
  // jsdom and old webviews may lack matchMedia: they get the desktop layout.
  const media = typeof window.matchMedia === "function" ? window.matchMedia("(width < 56.25rem)") : undefined;
  const narrow = ref(media?.matches ?? false);
  const onChange = (event: MediaQueryListEvent) => {
    narrow.value = event.matches;
  };
  media?.addEventListener("change", onChange);
  onBeforeUnmount(() => media?.removeEventListener("change", onChange));
  return narrow;
};
