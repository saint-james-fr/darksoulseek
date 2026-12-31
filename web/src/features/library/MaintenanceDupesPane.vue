<script setup lang="ts">
import { computed, ref } from "vue";

import { commands, confirmAction, inShell } from "@/shared/ipc";
import { notify } from "@/shared/notify";
import UiButton from "@/shared/ui/UiButton.vue";
import UiCheckbox from "@/shared/ui/UiCheckbox.vue";
import UiMiniWaveform from "@/shared/ui/UiMiniWaveform.vue";
import UiSidePane from "@/shared/ui/UiSidePane.vue";

import { libraryAudioUrl } from "./library-audio-url";
import { pathFileName } from "./maintenance-display";
import { maintenanceFilesLabel } from "./maintenance-page-batch";
import type { DupeGroup } from "./maintenance-row-settle";
import type { MaintenancePageContext } from "./use-maintenance-page";

const props = defineProps<{ group: DupeGroup | null; page: MaintenancePageContext }>();

const emit = defineEmits<{ close: [] }>();

/** The copy picked in each group, so a choice survives a look at another group. */
const picked = ref<Record<string, string>>({});

/** The first copy until the user picks another. Only a copy the group still holds can be the one that stays. */
const keeper = computed(() => {
  const { group } = props;
  const copies = group?.copyPaths ?? [];
  return (copies.find((copy) => copy.path === picked.value[group?.key ?? ""]) ?? copies[0])?.path;
});

const dropping = ref(false);

const dropOthers = async (group: DupeGroup) => {
  const kept = keeper.value;
  const drops = group.copyPaths.filter((copy) => copy.path !== kept);
  if (kept === undefined || drops.length === 0) {
    return;
  }
  const { displayPath, completeCopy, completeDupeGroup } = props.page;
  const preview = drops.map((copy) => displayPath(copy.path)).join("\n");
  if (
    !(await confirmAction(
      `Drop ${maintenanceFilesLabel(drops.length)} and keep one?\n\nKeep: ${displayPath(kept)}\n\n${preview}`,
    ))
  ) {
    return;
  }
  const key = `maintenance-dupes:${group.key}`;
  notify.dismiss(key);
  dropping.value = true;
  try {
    for (const copy of drops) {
      await commands.dropDuplicateCopy(group.release, kept, copy.path);
      completeCopy(copy.path);
    }
    completeDupeGroup(group);
    if (props.group?.key === group.key) {
      emit("close");
    }
    notify.success(`Dropped ${String(drops.length)} ${drops.length === 1 ? "copy" : "copies"}`, {
      key,
      description: `Kept ${displayPath(kept)}`,
    });
  } catch (failure) {
    notify.failure(`Could not drop every other copy of ${group.title}`, failure, { key });
  } finally {
    dropping.value = false;
  }
};
</script>

<template>
  <UiSidePane
    :open="group !== null"
    :title="group?.title ?? 'Duplicate copies'"
    subtitle="Choose one keeper, then drop every other copy in one step."
    @close="emit('close')"
  >
    <ul v-if="group" class="dupe-copies">
      <li
        v-for="copy in group.copyPaths"
        :key="copy.path"
        class="dupe-copy"
        :class="{ 'dupe-copy-keeper': keeper === copy.path }"
      >
        <span class="dupe-copy-pick">
          <UiCheckbox
            :model-value="keeper === copy.path"
            :label="`Keep ${page.displayPath(copy.path)}`"
            hide-label
            @update:model-value="(on) => on && (picked[group!.key] = copy.path)"
          />
        </span>
        <div class="dupe-copy-body">
          <span class="dupe-copy-path">{{ copy.position }} · {{ page.displayPath(copy.path) }}</span>
          <!-- The daemon serves the files; the desktop window has no address to play them from. -->
          <UiMiniWaveform
            v-if="!inShell()"
            :src="libraryAudioUrl(copy.path)"
            :label="pathFileName(copy.path)"
          />
        </div>
      </li>
    </ul>
    <template v-if="group" #footer>
      <UiButton size="sm" variant="danger" :busy="dropping" @click="void dropOthers(group)">
        Drop other copies
      </UiButton>
    </template>
  </UiSidePane>
</template>

<style scoped>
.dupe-copies {
  display: grid;
  gap: var(--space-sm);
  margin: 0;
  padding: 0;
  list-style: none;
}

.dupe-copy {
  display: grid;
  grid-template-columns: auto minmax(0, 1fr);
  gap: var(--space-md);
  align-items: start;
  padding: var(--space-sm);
  border-bottom: var(--border-hairline) solid var(--color-hairline);
}

.dupe-copy-keeper {
  border-radius: var(--radius-md);
  background: var(--color-selected);
}

.dupe-copy-pick {
  display: flex;
  align-items: center;
  align-self: start;
  padding-block-start: var(--space-2xs);
}

.dupe-copy-body {
  display: grid;
  gap: var(--space-xs);
  min-width: 0;
}

.dupe-copy-path {
  overflow: hidden;
  color: var(--color-fg-3);
  font-size: var(--font-size-callout);
  text-overflow: ellipsis;
  white-space: nowrap;
}

.dupe-copy-body :deep(.mini-wave) {
  width: 100%;
  max-width: 100%;
}
</style>
