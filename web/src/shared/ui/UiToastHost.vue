<script setup lang="ts">
/**
 * Where toasts appear, mounted once for the whole app. Raise one with `notify`; nothing else talks to this.
 *
 * A toast never takes the focus. F8 goes to the newest one; Escape there dismisses it, and the focus returns to where
 * it came from. Escape anywhere else belongs to the drawer, the palette or the pane that is open.
 */
import { onBeforeUnmount, onMounted, useTemplateRef, watch } from "vue";

import { dismissToast, holdToasts, releaseToasts, toasts } from "./toast-store";
import UiToast from "./UiToast.vue";

const region = useTemplateRef<HTMLElement>("region");
/** Where the focus was before it entered the region. */
let origin: HTMLElement | null = null;

const holdsFocus = () => region.value?.contains(document.activeElement) ?? false;

const leave = () => {
  const target = origin?.isConnected ? origin : document.querySelector<HTMLElement>("main");
  origin = null;
  target?.focus({ preventScroll: true });
};

const dismiss = (key: string) => {
  if (holdsFocus()) {
    leave();
  }
  dismissToast(key);
};

const act = (toast: (typeof toasts.value)[number]) => {
  dismiss(toast.key);
  toast.action?.run();
};

const onFocusIn = (event: FocusEvent) => {
  const from = event.relatedTarget;
  if (from instanceof HTMLElement && !region.value?.contains(from)) {
    origin = from;
  }
  holdToasts("focus");
};

const onFocusOut = (event: FocusEvent) => {
  const to = event.relatedTarget;
  if (to instanceof Node && region.value?.contains(to)) {
    return;
  }
  // No target means the window lost the focus: it comes back here, so the way back is still wanted.
  if (to !== null) {
    origin = null;
  }
  releaseToasts("focus");
};

const onEscape = (event: KeyboardEvent) => {
  const card = event.target instanceof Element ? event.target.closest<HTMLElement>("[data-key]") : null;
  if (card?.dataset.key !== undefined) {
    dismiss(card.dataset.key);
  }
};

const onKeydown = (event: KeyboardEvent) => {
  if (event.key !== "F8" || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) {
    return;
  }
  const cards = region.value?.querySelectorAll<HTMLElement>("[data-toast]");
  const newest = cards?.[cards.length - 1];
  if (newest) {
    event.preventDefault();
    newest.focus();
  }
};

const onVisibility = () => {
  if (document.hidden) {
    holdToasts("hidden");
  } else {
    releaseToasts("hidden");
  }
};

// A card that goes away takes its hover and focus with it, and not every browser says so.
let focused = false;
watch(
  toasts,
  () => {
    focused = holdsFocus();
  },
  { flush: "pre" },
);
watch(
  toasts,
  (shown) => {
    if (focused && !holdsFocus()) {
      releaseToasts("focus");
      leave();
    }
    if (shown.length === 0) {
      releaseToasts("hover");
    }
  },
  { flush: "post" },
);

/** A leaving card keeps its place while it fades, so the others can close the gap under it. */
const holdPlace = (element: Element) => {
  const list = element.parentElement;
  if (element instanceof HTMLElement && list) {
    const { offsetTop, offsetHeight, offsetWidth } = element;
    element.style.setProperty("--toast-start", `${String(offsetTop)}px`);
    element.style.setProperty("--toast-end", `${String(list.offsetHeight - offsetTop - offsetHeight)}px`);
    element.style.inlineSize = `${String(offsetWidth)}px`;
  }
};

onMounted(() => {
  window.addEventListener("keydown", onKeydown);
  document.addEventListener("visibilitychange", onVisibility);
  onVisibility();
});
onBeforeUnmount(() => {
  window.removeEventListener("keydown", onKeydown);
  document.removeEventListener("visibilitychange", onVisibility);
});
</script>

<template>
  <section
    ref="region"
    class="toasts"
    role="region"
    aria-label="Notifications"
    @focusin="onFocusIn"
    @focusout="onFocusOut"
    @keydown.esc.stop.prevent="onEscape"
    @pointerenter="holdToasts('hover')"
    @pointerleave="releaseToasts('hover')"
  >
    <TransitionGroup tag="ol" name="toast" class="stack" aria-live="polite" @before-leave="holdPlace">
      <!-- An error announces itself; "off" keeps the polite list from reading it a second time. -->
      <li
        v-for="toast in toasts"
        :key="toast.id"
        :data-key="toast.key"
        :aria-live="toast.tone === 'error' ? 'off' : undefined"
      >
        <!-- Keyed by revision: a new message is a new element, so a screen reader hears it even in the same place. -->
        <UiToast
          :key="toast.revision"
          :tone="toast.tone"
          :title="toast.title"
          :description="toast.description"
          :action-label="toast.action?.label"
          :pending="toast.pending"
          @dismiss="dismiss(toast.key)"
          @action="act(toast)"
        />
      </li>
    </TransitionGroup>
  </section>
</template>

<style scoped>
/* The start of the main column: row verbs, sheet footers and header actions are all on the trailing edge. */
.toasts {
  position: fixed;
  z-index: var(--z-toast);
  inset-inline-start: var(--space-2xl);

  /* Above the transfer strip, level with the selection bar's own foot. */
  inset-block-end: calc(var(--space-lg) + var(--size-control-sm));
  inline-size: min(27.75rem, calc(100vw - 2 * var(--space-2xl)));
  pointer-events: none;
}

body:has(.shell) .toasts {
  inset-inline-start: calc(var(--size-rail) + var(--space-2xl));
  inline-size: min(27.75rem, calc(100vw - var(--size-rail) - 2 * var(--space-2xl)));
}

/* The selection bar floats in this column too: the stack rises above it. */
body:has(.selection-bar) .toasts {
  inset-block-end: calc(var(--space-lg) + 2 * var(--size-control-sm) + 2 * var(--space-sm) + var(--space-md));
}

.stack {
  position: relative;
  display: grid;
  gap: var(--space-md);
  margin: 0;
  padding: 0;
  list-style: none;
}

.toast-enter-active,
.toast-move {
  transition:
    opacity var(--duration-normal) var(--ease-out),
    transform var(--duration-normal) var(--ease-out);
}

.toast-enter-from {
  opacity: 0;
  transform: translateY(var(--space-md));
}

.toast-leave-active {
  --toast-start: auto;
  --toast-end: auto;

  position: absolute;
  inset-block-end: var(--toast-end);
  transition: opacity var(--duration-fast) var(--ease-out);
}

.toast-leave-to {
  opacity: 0;
}

/* A phone's foot belongs to the dock, the selection bar and the sheets: toasts come from under the top bar. */
@media (width < 56.25rem) {
  .toasts,
  body:has(.shell) .toasts,
  body:has(.selection-bar) .toasts {
    inset-block: calc(env(safe-area-inset-top) + var(--space-md)) auto;
    inset-inline: var(--space-md);
    inline-size: auto;
  }

  body:has(.shell) .toasts {
    inset-block-start: calc(var(--size-drag-zone) + env(safe-area-inset-top) + var(--space-md));
  }

  .toast-enter-from {
    transform: translateY(calc(-1 * var(--space-md)));
  }

  .toast-leave-active {
    inset-block: var(--toast-start) auto;
  }
}
</style>
