<script setup lang="ts">
import { useId } from "vue";

/** One titled part of a page (a settings section, a setup step): heading, what it is for, then its content. */
defineProps<{
  title: string;
  note: string;
}>();

const titleId = useId();
</script>

<template>
  <section class="grid gap-lg" :aria-labelledby="titleId">
    <header class="grid gap-2xs">
      <h2 :id="titleId">{{ title }}</h2>
      <p class="m-0 max-w-[60ch] text-callout text-fg-2">{{ note }}</p>
    </header>
    <slot />
  </section>
</template>
