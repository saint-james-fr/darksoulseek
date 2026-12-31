<script setup lang="ts">
import { ref, watch } from "vue";

import { confirmAction } from "@/shared/ipc";
import UiButton from "@/shared/ui/UiButton.vue";
import UiCheckbox from "@/shared/ui/UiCheckbox.vue";
import UiSidePane from "@/shared/ui/UiSidePane.vue";

import MaintenanceRowDone from "./MaintenanceRowDone.vue";
import { maintenanceFilesLabel } from "./maintenance-page-batch";
import { missingRowKey } from "./maintenance-row-settle";
import type { MaintenancePageContext } from "./use-maintenance-page";

/** The files of one folder that no track points at, as the scan listed them. */
type ExtraFolder = { paths: string[] };

const props = defineProps<{ folder: ExtraFolder | null; page: MaintenancePageContext }>();

const emit = defineEmits<{ close: [] }>();

const picked = ref<ReadonlySet<string>>(new Set());

watch(
  () => props.folder,
  () => {
    picked.value = new Set();
  },
);

const pick = (path: string, on: boolean) => {
  const next = new Set(picked.value);
  if (on) {
    next.add(path);
  } else {
    next.delete(path);
  }
  picked.value = next;
};

const deletePicked = async () => {
  const { folder, page } = props;
  const paths = [...picked.value];
  const preview = paths.map((path) => page.displayPath(path)).join("\n");
  if (
    await confirmAction(
      `Delete ${maintenanceFilesLabel(paths.length)} from the library?\n\n${preview}\n\nThis cannot be undone.`,
    )
  ) {
    page.deleteFiles(paths);
    if (props.folder === folder) {
      emit("close");
    }
  }
};
</script>

<template>
  <UiSidePane
    :open="folder !== null"
    title="Extra files in folder"
    subtitle="Select untracked files to remove. Link to catalog when the file belongs on a missing track."
    @close="emit('close')"
  >
    <ul v-if="folder" class="extra-files">
      <li v-for="path in folder.paths" :key="path">
        <UiCheckbox
          :model-value="picked.has(path)"
          :label="page.displayPath(path)"
          @update:model-value="(on) => pick(path, on === true)"
        />
        <template v-for="track in page.missingAt(path)" :key="track.position">
          <MaintenanceRowDone :done="page.isRowSettling(missingRowKey(path))">
            <UiButton size="sm" :busy="page.filingPath.value === path" @click="page.fileIt.mutate(track)">
              Link to catalog
            </UiButton>
          </MaintenanceRowDone>
        </template>
      </li>
    </ul>
    <template v-if="folder" #footer>
      <UiButton
        size="sm"
        variant="danger"
        :disabled="picked.size === 0 || page.running.value"
        @click="void deletePicked()"
      >
        Delete selected
      </UiButton>
    </template>
  </UiSidePane>
</template>

<style scoped>
.extra-files {
  display: grid;
  gap: var(--space-md);
  margin: 0;
  padding: 0;
  list-style: none;
}

.extra-files li {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-md);
  padding: var(--space-sm) 0;
  border-bottom: var(--border-hairline) solid var(--color-hairline);
}
</style>
