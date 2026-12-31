<script setup lang="ts">
import { nextTick, ref, watch } from "vue";

import UiIconButton from "./UiIconButton.vue";

/**
 * A secondary pane over the page: docked at the trailing edge, a bottom sheet on a phone. It takes the focus when it
 * opens and gives it back when it closes; Escape, the scrim and the close button all emit `close`.
 */
const { open, title, subtitle, label } = defineProps<{
  open: boolean;
  title: string;
  subtitle?: string;
  /** What the pane is called when its title is a live line ("12 sources · 3 of 4 missing tracks"). */
  label?: string;
}>();

const emit = defineEmits<{ close: [] }>();

defineSlots<{
  /** Scrolls as a whole, unless the content brings its own scroller. */
  default?: () => unknown;
  /** Actions, on the trailing edge. */
  footer?: () => unknown;
}>();

const aside = ref<HTMLElement | null>(null);
let opener: HTMLElement | null = null;

watch(
  () => open,
  async (isOpen) => {
    if (isOpen) {
      opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      await nextTick();
      aside.value?.focus();
    } else if (opener) {
      opener.focus();
      opener = null;
    }
  },
);
</script>

<template>
  <Teleport to="body">
    <Transition name="side-pane">
      <div v-if="open" class="pane-layer">
        <button type="button" class="scrim" aria-label="Dismiss overlay" @click="emit('close')" />
        <aside
          ref="aside"
          class="pane"
          role="complementary"
          :aria-label="label ?? title"
          tabindex="-1"
          @keydown.esc.stop="emit('close')"
        >
          <header class="pane-head">
            <div>
              <h2 class="title">{{ title }}</h2>
              <p v-if="subtitle" class="subtitle">{{ subtitle }}</p>
            </div>
            <UiIconButton
              icon="x"
              :label="label ? `Close ${label.toLowerCase()}` : 'Close'"
              @click="emit('close')"
            />
          </header>
          <div class="body">
            <slot />
          </div>
          <footer v-if="$slots.footer" class="pane-foot">
            <slot name="footer" />
          </footer>
        </aside>
      </div>
    </Transition>
  </Teleport>
</template>

<style scoped>
.pane-layer {
  position: fixed;
  inset: 0;
  z-index: var(--z-overlay);
  display: flex;
  justify-content: flex-end;
  pointer-events: auto;
}

.scrim {
  position: absolute;
  inset: 0;
  margin: 0;
  padding: 0;
  border: none;
  background-color: var(--color-scrim);
  cursor: default;
}

.pane {
  position: relative;
  z-index: 1;
  display: flex;
  flex-direction: column;
  width: min(44rem, 100vw);
  max-width: 100%;
  block-size: 100%;
  padding: var(--space-xl);
  gap: var(--space-md);
  border-inline-start: var(--border-hairline) solid var(--color-hairline);
  background-color: var(--color-panel);
  box-shadow: var(--shadow-overlay);
}

/* The panel takes focus when it opens so Escape and Tab start here; it isn't a control, so no ring. */
.pane:focus {
  outline: none;
}

.side-pane-enter-active .scrim,
.side-pane-leave-active .scrim {
  transition: opacity var(--duration-fast) var(--ease-out);
}

.side-pane-enter-active .pane,
.side-pane-leave-active .pane {
  transition: transform var(--duration-fast) var(--ease-out);
}

.side-pane-enter-from .scrim,
.side-pane-leave-to .scrim {
  opacity: 0;
}

.side-pane-enter-from .pane,
.side-pane-leave-to .pane {
  transform: translateX(100%);
}

@media (prefers-reduced-motion: reduce) {
  .side-pane-enter-active .scrim,
  .side-pane-leave-active .scrim,
  .side-pane-enter-active .pane,
  .side-pane-leave-active .pane {
    transition-duration: var(--duration-press);
  }
}

.pane-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-md);
}

/* The close glyph, not its larger hit area, lines up with the content below. */
.pane-head > :last-child {
  margin-inline-end: calc((var(--size-icon-lg) - var(--size-control-md)) / 2);
}

@media (width < 56.25rem) {
  .pane-head > :last-child {
    margin-inline-end: calc((var(--size-icon-lg) - var(--size-tap)) / 2);
  }
}

.title {
  margin: 0;
  color: var(--color-fg);
  font-size: var(--font-size-body);
  font-weight: var(--font-weight-semibold);
  line-height: var(--line-height-body);
}

.subtitle {
  margin: var(--space-2xs) 0 0;
  color: var(--color-fg-2);
  font-size: var(--font-size-callout);
  line-height: var(--line-height-body);
}

.body {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: var(--space-md);
  min-height: 0;
  overflow: auto;
}

.pane-foot {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: var(--space-md);
  padding-block-start: var(--space-md);
  border-block-start: var(--border-hairline) solid var(--color-hairline);
}

/* Phone widths: the side pane becomes a bottom sheet — full width, rounded top, same scrim and drawer motion as the
   navigation drawer. Its foot stays above the safe area. */
@media (width < 56.25rem) {
  .pane-layer {
    align-items: flex-end;
  }

  .pane {
    inline-size: 100%;
    max-inline-size: none;
    block-size: min(86dvh, 100%);
    padding: var(--space-md) var(--space-md) calc(var(--space-md) + env(safe-area-inset-bottom));
    border-inline-start: 0;
    border-block-start: var(--border-hairline) solid var(--color-line);
    border-start-start-radius: var(--radius-lg);
    border-start-end-radius: var(--radius-lg);
    box-shadow: var(--shadow-lg);
  }

  .side-pane-enter-active .pane,
  .side-pane-leave-active .pane {
    transition: transform var(--duration-normal) var(--ease-drawer);
  }

  .side-pane-enter-from .pane,
  .side-pane-leave-to .pane {
    transform: translateY(100%);
  }

  .pane-foot {
    padding-block-end: var(--space-xs);
  }
}
</style>
