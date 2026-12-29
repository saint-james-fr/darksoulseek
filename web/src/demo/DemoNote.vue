<script setup lang="ts">
import { ref } from "vue";

import UiButton from "@/shared/ui/UiButton.vue";

const open = ref(true);
</script>

<template>
  <aside
    v-if="open"
    aria-label="About this demo"
    class="fixed end-xl bottom-3xl max-w-[21rem] rounded-lg border border-line bg-panel p-lg text-callout text-fg shadow-lg"
    style="z-index: var(--z-dock)"
  >
    <p class="m-0">
      <strong>This is a demo.</strong> The records and the people are made up, nothing is downloaded, and time
      runs faster. Turn on <a class="text-link underline" href="#/auto">Auto</a> and watch the collection
      fill.
    </p>
    <p class="m-0 pt-md flex items-center justify-between">
      <a class="text-link underline" href="../">Get the real app</a>
      <UiButton @click="open = false">Hide</UiButton>
    </p>
  </aside>
</template>
