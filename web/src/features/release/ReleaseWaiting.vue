<script setup lang="ts">
/** Finished downloads the library cannot take now: which files, why, and that nothing is lost. */
import type { WaitingFileDto } from "@/shared/ipc";
import UiPill from "@/shared/ui/UiPill.vue";
import { waitingReasons } from "@/shared/waiting-files";

const { files } = defineProps<{ files: readonly WaitingFileDto[] }>();
</script>

<template>
  <section class="waiting" aria-labelledby="waiting-title">
    <h2 id="waiting-title">Waiting to be filed</h2>
    <p v-for="reason in waitingReasons(files)" :key="reason" class="reason">{{ reason }}</p>
    <ul class="files" aria-labelledby="waiting-title">
      <li v-for="{ track, file } in files" :key="track">
        <UiPill tone="warn">Track {{ track }}</UiPill>
        <span class="file">{{ file }}</span>
      </li>
    </ul>
    <p class="note">
      {{ files.length === 1 ? "The download is" : "The downloads are" }} finished and safe, and
      {{ files.length === 1 ? "is" : "are" }} filed by {{ files.length === 1 ? "itself" : "themselves" }} once
      this is fixed.
    </p>
  </section>
</template>

<style scoped>
.waiting {
  display: grid;
  gap: var(--space-sm);
  padding: var(--space-md);
  border: var(--border-hairline) solid var(--color-hairline);
  border-radius: var(--radius-md);
  background-color: var(--color-panel);
}

.waiting h2 {
  margin: 0;
  font-size: var(--font-size-title-3);
  font-weight: var(--font-weight-medium);
  line-height: var(--line-height-title-3);
}

.reason,
.note {
  margin: 0;
  font-size: var(--font-size-callout);
  line-height: var(--line-height-callout);
  overflow-wrap: anywhere;
}

.note {
  color: var(--color-fg-2);
}

.files {
  display: grid;
  gap: var(--space-xs);
  margin: 0;
  padding: 0;
  font-size: var(--font-size-callout);
  list-style: none;
}

.files li {
  display: flex;
  align-items: center;
  gap: var(--space-sm);
}

.file {
  min-width: 0;
  overflow-wrap: anywhere;
}
</style>
