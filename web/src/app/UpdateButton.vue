<script setup lang="ts">
/**
 * A small mark in the shell while a newer version is out, and the panel it opens. It links; the user installs. Nothing
 * to close: the mark goes when the app is up to date, and an answer of `unknown` (offline) shows nothing.
 *
 * The panel is a native popover: Escape, a click outside, focus return and `aria-expanded` come from the browser.
 */
import { useQuery } from "@tanstack/vue-query";
import { computed, onBeforeUnmount, ref, useId } from "vue";

import { notify } from "@/shared/notify";
import { openLink } from "@/shared/open-outside";
import UiButton from "@/shared/ui/UiButton.vue";
import UiIconButton from "@/shared/ui/UiIconButton.vue";

import { updateCheckQuery } from "./queries";

const panelId = useId();
const check = useQuery(updateCheckQuery);
const update = computed(() => (check.data.value?.status === "available" ? check.data.value : null));

/** Browsers offer the clipboard on HTTPS and localhost only; on a plain LAN address the command is still selectable. */
const canCopy = "clipboard" in navigator;
const COPIED_MS = 2_000;
const copied = ref(false);
let revert: number | undefined;

const copy = async (text: string) => {
  notify.dismiss("update-copy");
  window.clearTimeout(revert);
  copied.value = false;
  try {
    await navigator.clipboard.writeText(text);
    copied.value = true;
    revert = window.setTimeout(() => {
      copied.value = false;
    }, COPIED_MS);
  } catch (error) {
    notify.failure("Could not copy the command", error, { key: "update-copy" });
  }
};

onBeforeUnmount(() => {
  window.clearTimeout(revert);
});
</script>

<template>
  <div v-if="update" class="update">
    <UiIconButton
      class="mark"
      icon="arrow-up-circle"
      :label="`Update available: ${update.latest}`"
      :popovertarget="panelId"
    />
    <div :id="panelId" popover class="panel" role="dialog" :aria-labelledby="`${panelId}-title`">
      <h2 :id="`${panelId}-title`">Version {{ update.latest }} is available</h2>
      <template v-if="update.action?.kind === 'show_pull'">
        <p>
          You have {{ update.current }}. Run this next to your compose file. If the file names a version,
          change it to {{ update.latest }} first.
        </p>
        <div class="command">
          <code>{{ update.action.compose_hint }}</code>
          <UiButton v-if="canCopy" size="sm" @click="void copy(update.action.compose_hint)">
            {{ copied ? "Copied" : "Copy" }}
          </UiButton>
        </div>
      </template>
      <p v-else>
        You have {{ update.current }}. Download the new version and install it over this one. Your library and
        settings stay.
      </p>
      <div class="actions">
        <UiButton
          v-if="update.notesUrl"
          variant="plain"
          class="max-shell:min-h-(--size-tap)"
          @click="void openLink(update.notesUrl)"
        >
          Release notes
        </UiButton>
        <UiButton
          v-if="update.action?.kind === 'open_url'"
          variant="primary"
          @click="void openLink(update.action.url)"
        >
          Download
        </UiButton>
      </div>
    </div>
  </div>
</template>

<style scoped>
.update {
  flex: none;
}

.mark,
.mark:hover:enabled {
  color: var(--color-accent);
}

/* The mark never moves (the rail's head, the top bar), so the panel is placed from the window, not measured. */
.panel {
  position: fixed;
  inset: calc(var(--space-sm) + var(--size-control-md) + var(--space-md)) auto auto var(--space-md);
  inline-size: 21rem;
  margin: 0;
  padding: var(--space-lg);
  border: 0;
  border-radius: var(--radius-md);
  background-color: var(--color-panel);
  box-shadow: var(--shadow-overlay);
  color: var(--color-fg);
}

.panel:popover-open {
  display: grid;
  gap: var(--space-md);
  animation: panel-in var(--duration-fast) var(--ease-out);
}

h2 {
  font-size: var(--font-size-title-3);
  line-height: var(--line-height-title-3);
}

p {
  margin: 0;
  color: var(--color-fg-2);
  font-size: var(--font-size-callout);
  line-height: var(--line-height-callout);
}

.command {
  display: flex;
  align-items: center;
  gap: var(--space-md);
  padding: var(--space-sm) var(--space-md);
  border-radius: var(--radius-sm);
  background-color: var(--color-panel-2);
}

code {
  flex: 1;
  min-width: 0;
  font-family: var(--font-mono);
  font-size: var(--font-size-callout);
  line-height: var(--line-height-callout);
  overflow-wrap: anywhere;
  user-select: all;
}

.actions {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: var(--space-lg);
}

@keyframes panel-in {
  from {
    translate: 0 -4px;
    opacity: 0;
  }
}

/* A phone gets a sheet, as the row menus do. */
@media (width < 56.25rem) {
  .panel {
    inset: auto 0 0;
    inline-size: auto;
    padding-block-end: calc(var(--space-lg) + env(safe-area-inset-bottom));
    border-radius: var(--radius-lg) var(--radius-lg) 0 0;
  }

  .panel::backdrop {
    background-color: var(--color-scrim);
  }

  @keyframes panel-in {
    from {
      translate: 0 24px;
      opacity: 0;
    }
  }
}

@media (prefers-reduced-motion: reduce) {
  .panel:popover-open {
    animation: none;
  }
}
</style>
