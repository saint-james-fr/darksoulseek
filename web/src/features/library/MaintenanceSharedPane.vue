<script setup lang="ts">
import { ref } from "vue";

import { commands, confirmAction, inShell, type SharedTrackDto } from "@/shared/ipc";
import { notify } from "@/shared/notify";
import UiButton from "@/shared/ui/UiButton.vue";
import UiMiniWaveform from "@/shared/ui/UiMiniWaveform.vue";
import UiSidePane from "@/shared/ui/UiSidePane.vue";

import { libraryAudioUrl } from "./library-audio-url";
import { pathFileName } from "./maintenance-display";
import type { SharedFile } from "./maintenance-row-settle";
import type { MaintenancePageContext } from "./use-maintenance-page";

const props = defineProps<{ file: SharedFile | null; page: MaintenancePageContext }>();

const emit = defineEmits<{ close: [] }>();

const keeping = ref<SharedTrackDto>();

const nameOf = (track: SharedTrackDto) => `${track.position} · ${track.title}`;

const keepFor = async (file: SharedFile, kept: SharedTrackDto) => {
  const others = file.tracks.filter((track) => track !== kept);
  const list = others.map((track) => `${nameOf(track)} (${track.artist} - ${track.album})`).join("\n");
  if (
    !(await confirmAction(
      `Keep this file for ${nameOf(kept)}?\n\nThese become missing again:\n${list}\n\nThe file is not deleted; it gets the tags of ${nameOf(kept)}.`,
    ))
  ) {
    return;
  }
  const key = `maintenance-shared:${file.key}`;
  notify.dismiss(key);
  keeping.value = kept;
  try {
    const ref = ({ release, position }: SharedTrackDto) => ({ release, position });
    await commands.keepSharedFile(ref(kept), others.map(ref));
    props.page.completeShared(file);
    if (props.file?.key === file.key) {
      emit("close");
    }
    notify.success(`Kept ${pathFileName(file.path)} for ${nameOf(kept)}`, { key });
  } catch (failure) {
    notify.failure(`Could not keep ${pathFileName(file.path)} for one track`, failure, { key });
  } finally {
    keeping.value = undefined;
  }
};
</script>

<template>
  <UiSidePane
    :open="file !== null"
    :title="file ? pathFileName(file.path) : 'Shared file'"
    subtitle="Several tracks use this one file, and it holds one song. Choose the track it belongs to; the others become missing again."
    @close="emit('close')"
  >
    <template v-if="file">
      <p class="shared-path">{{ page.displayPath(file.path) }}</p>
      <!-- The daemon serves the files; the desktop window has no address to play them from. -->
      <UiMiniWaveform v-if="!inShell()" :src="libraryAudioUrl(file.path)" :label="pathFileName(file.path)" />
      <ul class="shared-tracks">
        <li v-for="track in file.tracks" :key="`${track.release}:${track.position}`">
          <div class="shared-track">
            <span>{{ nameOf(track) }}</span>
            <span class="shared-album">{{ track.artist }} - {{ track.album }}</span>
          </div>
          <UiButton
            size="sm"
            :aria-label="`Keep for ${nameOf(track)}, ${track.album}`"
            :busy="keeping === track"
            :disabled="keeping !== undefined"
            @click="void keepFor(file, track)"
          >
            Keep for this track
          </UiButton>
        </li>
      </ul>
    </template>
  </UiSidePane>
</template>

<style scoped>
.shared-path,
.shared-album {
  margin: 0;
  color: var(--color-fg-3);
  font-size: var(--font-size-callout);
  overflow-wrap: anywhere;
}

.shared-tracks {
  display: grid;
  margin: 0;
  padding: 0;
  list-style: none;
}

.shared-tracks li {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-md);
  padding: var(--space-sm) var(--space-2xs);
  border-bottom: var(--border-hairline) solid var(--color-hairline);
}

.shared-track {
  display: grid;
  min-width: 0;
}
</style>
