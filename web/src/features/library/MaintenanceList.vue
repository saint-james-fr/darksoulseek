<script setup lang="ts" generic="Row">
import { computed } from "vue";

import UiCheckbox from "@/shared/ui/UiCheckbox.vue";
import UiCover from "@/shared/ui/UiCover.vue";
import UiEmptyState from "@/shared/ui/UiEmptyState.vue";
import UiListRow from "@/shared/ui/UiListRow.vue";
import type { Density } from "@/shared/ui/density";

import MaintenanceRowDone from "./MaintenanceRowDone.vue";
import type { MaintenancePageContext } from "./use-maintenance-page";

/**
 * One lane of findings: its head, its empty state and its rows. The lanes share one row grammar and one set of column
 * tracks: pick (`rowsAre`), a reserved art column (`coverOf`), the record and the action.
 */
const { rows, rowKey, rowsAre, coverOf, density, page } = defineProps<{
  title: string;
  empty: { title: string; body: string };
  rows: Row[];
  /** Names the row in the selection and while it settles. */
  rowKey: (row: Row) => string;
  describe: (row: Row) => { artist?: string; title: string; meta: string };
  /** What the head calls the rows that can be ticked. Absent: this lane has no selection. */
  rowsAre?: string;
  /** The release whose art the row shows. The column stays for a release without art, so the head lines up. */
  coverOf?: (row: Row) => number;
  density: Density;
  page: MaintenancePageContext;
}>();

defineSlots<{
  /** What the lane holds, under its title. */
  default: () => unknown;
  /** The verb for the whole lane, beside its title. */
  headAction?: () => unknown;
  action: (props: { row: Row }) => unknown;
  below?: (props: { row: Row }) => unknown;
}>();

const columns = computed(() => {
  if (rowsAre === undefined) {
    return "grid-cols-[minmax(0,1fr)_max-content]";
  }
  return coverOf === undefined
    ? "grid-cols-[auto_minmax(0,1fr)_max-content]"
    : "grid-cols-[auto_var(--cover-size)_minmax(0,1fr)_max-content] max-shell:grid-cols-[auto_var(--size-row-compact)_minmax(0,1fr)_max-content]";
});
</script>

<template>
  <div class="lane-head mb-sm grid min-h-[3.25rem] gap-2xs">
    <div class="flex flex-wrap items-center justify-between gap-sm">
      <h2 id="findings-title">{{ title }}</h2>
      <slot name="headAction" />
    </div>
    <p class="note m-0 text-callout text-fg-2"><slot /></p>
  </div>
  <UiEmptyState v-if="rows.length === 0" icon="check" :title="empty.title" :body="empty.body" />
  <template v-else>
    <div
      v-if="rowsAre !== undefined"
      class="rows-head -mb-lg grid items-center gap-(--row-gap) border-b-[length:var(--border-hairline)] border-line py-xs text-callout text-fg-3"
      :class="columns"
    >
      <span class="pick flex justify-center">
        <UiCheckbox
          :model-value="page.selection.all.value"
          label="Select every row"
          hide-label
          @update:model-value="(on) => page.selection.toggleAll(on === true)"
        />
      </span>
      <span v-if="coverOf" class="w-(--cover-size)" aria-hidden="true" />
      <span aria-hidden="true">{{ rowsAre }}</span>
      <span aria-hidden="true" />
    </div>
    <TransitionGroup
      tag="ul"
      class="library-rows m-0 grid list-none divide-y-[length:var(--border-hairline)] divide-line p-0 [&>li[data-settling=true]]:opacity-(--opacity-dimmed)"
      name="maintenance-row"
      leave-active-class="overflow-hidden transition-[opacity,max-height] duration-(--duration-fast) ease-out"
      leave-to-class="max-h-0 opacity-0"
      aria-labelledby="findings-title"
    >
      <li
        v-for="row in rows"
        :key="rowKey(row)"
        :data-settling="page.isRowSettling(rowKey(row)) ? 'true' : undefined"
      >
        <UiListRow compact :density="density" v-bind="describe(row)" :class="columns">
          <template v-if="rowsAre !== undefined" #pick>
            <UiCheckbox
              :model-value="page.selection.has(rowKey(row))"
              :label="`Select ${[describe(row).artist, describe(row).title].filter(Boolean).join(' — ')}`"
              hide-label
              @update:model-value="(on) => page.selection.toggle(rowKey(row), on === true)"
            />
          </template>
          <template v-if="coverOf" #cover>
            <UiCover
              v-if="page.thumbUrlFor(coverOf(row))"
              :url="page.thumbUrlFor(coverOf(row))"
              :size="density === 'compact' ? 'sm' : 'md'"
            />
          </template>
          <template #trailing>
            <MaintenanceRowDone :done="page.isRowSettling(rowKey(row))">
              <slot name="action" :row="row" />
            </MaintenanceRowDone>
          </template>
        </UiListRow>
        <slot name="below" :row="row" />
      </li>
    </TransitionGroup>
  </template>
</template>
