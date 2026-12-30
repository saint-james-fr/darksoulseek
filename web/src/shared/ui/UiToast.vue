<script setup lang="ts">
import { onMounted, ref, useId, useTemplateRef } from "vue";

import type { IconName } from "./icons";
import type { ToastTone } from "./toast-store";
import UiButton from "./UiButton.vue";
import UiIcon from "./UiIcon.vue";
import UiIconButton from "./UiIconButton.vue";

const { tone, pending } = defineProps<{
  tone: ToastTone;
  title: string;
  description?: string | undefined;
  actionLabel?: string | undefined;
  /** The work it is about is still running. */
  pending?: boolean | undefined;
}>();

const emit = defineEmits<{ action: []; dismiss: [] }>();

/** The tone is the icon's colour and its shape, never the card's: a refusal is not a red box over the page. */
const LOOK: Record<ToastTone, { icon: IconName; paint: string }> = {
  success: { icon: "check-circle", paint: "text-ok" },
  error: { icon: "alert", paint: "text-bad" },
  warning: { icon: "alert-triangle", paint: "text-warn" },
  info: { icon: "info", paint: "text-info" },
};

const titleId = useId();
const details = useTemplateRef<HTMLElement>("details");
/** A description taller than its box scrolls, so the keyboard has to be able to reach it. */
const scrolls = ref(false);

onMounted(() => {
  const box = details.value;
  scrolls.value = box !== null && box.scrollHeight > box.clientHeight;
});
</script>

<template>
  <!-- Only an error interrupts. The others are read by the polite list they are added to. -->
  <div
    class="toast pointer-events-auto grid grid-cols-[auto_minmax(0,1fr)_auto] items-start gap-md rounded-md border-[length:var(--border-hairline)] border-hairline-strong bg-panel py-lg ps-lg pe-md text-fg shadow-overlay max-shell:py-md"
    :role="tone === 'error' ? 'alert' : 'group'"
    :aria-labelledby="titleId"
    aria-atomic="true"
    tabindex="-1"
    data-toast
    :data-tone="tone"
  >
    <span class="mark" :class="LOOK[tone].paint" :data-pending="pending ? 'true' : undefined">
      <UiIcon :name="pending ? 'refresh' : LOOK[tone].icon" size="lg" />
    </span>
    <div class="copy grid min-w-0 gap-2xs">
      <p :id="titleId" class="m-0 text-body font-medium text-fg [overflow-wrap:anywhere]">{{ title }}</p>
      <p
        v-if="description"
        ref="details"
        class="details m-0 overflow-y-auto text-callout text-fg-2 select-text [overflow-wrap:anywhere]"
        :tabindex="scrolls ? 0 : undefined"
      >
        {{ description }}
      </p>
      <div v-if="actionLabel" class="flex justify-end pt-sm">
        <UiButton size="sm" @click="emit('action')">{{ actionLabel }}</UiButton>
      </div>
    </div>
    <UiIconButton class="close" icon="x" size="sm" label="Dismiss" @click="emit('dismiss')" />
  </div>
</template>

<style scoped>
/* The icon and the x sit on the title's line, whatever comes under it. */
.mark {
  display: grid;
  place-items: center;
  block-size: var(--line-height-body);
}

.close {
  margin-block: calc((var(--line-height-body) - var(--size-control-sm)) / 2);
}

.details {
  max-block-size: calc(6 * var(--line-height-callout));
}

.mark[data-pending] {
  animation: turn var(--duration-pulse) var(--ease-in-out) infinite;
}

@keyframes turn {
  to {
    rotate: 1turn;
  }
}

/* A finger-sized x must not make a one-line card taller than its text needs. */
@media (width < 56.25rem) {
  .mark,
  .copy {
    margin-block-start: calc((var(--size-tap) - var(--line-height-body)) / 2);
  }

  .copy {
    margin-block-end: calc((var(--size-tap) - var(--line-height-body)) / 2);
  }

  .toast {
    padding-block: 0;
    padding-inline-end: 0;
  }

  .close {
    margin-block: 0;
  }
}
</style>
