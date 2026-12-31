<script setup lang="ts">
import { useMutation, useQuery, useQueryClient } from "@tanstack/vue-query";
import { computed } from "vue";

import { releaseKeys } from "@/app/queries";
import { commands, type HandlingRow } from "@/shared/ipc";
import { failureToast } from "@/shared/failure-toast";
import { notify } from "@/shared/notify";
import UiButton from "@/shared/ui/UiButton.vue";
import UiCheckbox from "@/shared/ui/UiCheckbox.vue";
import UiDensityControl from "@/shared/ui/UiDensityControl.vue";
import UiEmptyState from "@/shared/ui/UiEmptyState.vue";
import UiListRow from "@/shared/ui/UiListRow.vue";
import UiLoadError from "@/shared/ui/UiLoadError.vue";
import UiPageHeader from "@/shared/ui/UiPageHeader.vue";
import UiSelectAll from "@/shared/ui/UiSelectAll.vue";
import UiSelectionBar from "@/shared/ui/UiSelectionBar.vue";
import UiSkeleton from "@/shared/ui/UiSkeleton.vue";
import { useDensity } from "@/shared/ui/density";
import { useBulkAction } from "@/shared/ui/use-bulk-action";
import { useSelection } from "@/shared/ui/use-selection";

import { HANDLING_EMPTY, handlingLine } from "./handling-text";

/**
 * Handling (10.3): failures the app is still retrying on its own. Its own destination, not a section of Transfers —
 * the question here is "what is the app retrying", and the answer is not a transfer that is moving.
 */
const client = useQueryClient();
const density = useDensity();

const handling = useQuery({ queryKey: ["handling"] as const, queryFn: () => commands.getHandling() });

const rows = computed(() => handling.data.value ?? []);

const refresh = () => {
  void client.invalidateQueries({ queryKey: ["handling"] });
  void client.invalidateQueries({ queryKey: releaseKeys.lists() });
};
const nameOf = (row: HandlingRow) => `${row.artist} — ${row.title}`;
const retryOne = useMutation({
  mutationFn: (row: HandlingRow) => commands.retryRelease(row.release),
  ...failureToast((row: HandlingRow) => ({
    key: `handling-retry:${String(row.release)}`,
    title: `Could not retry ${nameOf(row)}`,
  })),
  onSuccess: (_result, row) => {
    refresh();
    notify.success("Retry started", { description: nameOf(row), key: "handling-retry" });
  },
});

const rowKey = (row: HandlingRow) => `${String(row.release)}-${row.track}`;
const selection = useSelection(
  () => rows.value.map(rowKey),
  () => "handling",
);
const bulk = useBulkAction({ drop: selection.drop, settled: refresh });

/** A retry is per release, so two ticked tracks of one release are one command. */
const retrySelected = () => {
  const picked = rows.value.filter((row) => selection.has(rowKey(row)));
  const releases = [...new Map(picked.map((row) => [row.release, row])).values()];
  return bulk.run(
    "Try now",
    { one: "retry", many: "retries", done: "started" },
    releases.map((release) => ({
      keys: picked.filter((row) => row.release === release.release).map(rowKey),
      label: nameOf(release),
      send: () => commands.retryRelease(release.release),
    })),
  );
};

/** The row grammar is shared; only these four tracks belong to Handling. */
const rowGrid =
  "grid-cols-[2rem_var(--cover-size)_minmax(0,1fr)_auto] max-shell:grid-cols-[2.75rem_var(--size-row-compact)_minmax(0,1fr)_auto]";
</script>

<template>
  <section
    class="handling grid gap-lg"
    :class="
      density === 'compact' ? '[--cover-size:var(--size-row-compact)]' : '[--cover-size:var(--size-row)]'
    "
    aria-labelledby="handling-title"
    :aria-busy="handling.isPending.value"
  >
    <UiPageHeader
      eyebrow="Hunt"
      title="Handling"
      title-id="handling-title"
      description="Failures the app is still retrying on its own. Stop the wait here, or open the release."
    >
      <template v-if="rows.length > 0" #status>
        {{ rows.length }} {{ rows.length === 1 ? "track" : "tracks" }} retrying
      </template>
      <template #actions>
        <UiDensityControl v-model="density" />
      </template>
    </UiPageHeader>
    <UiSelectionBar :count="selection.size.value" @clear="selection.clear()">
      <UiButton
        variant="primary"
        size="sm"
        :busy="bulk.running.value !== null"
        :disabled="bulk.running.value !== null"
        @click="retrySelected"
        >Try selected now</UiButton
      >
    </UiSelectionBar>
    <UiSkeleton v-if="handling.isPending.value" shape="row" :lines="2" />
    <UiLoadError
      v-else-if="handling.isError.value && !handling.data.value"
      title="Could not load Handling"
      @retry="handling.refetch()"
    />
    <UiEmptyState
      v-else-if="rows.length === 0"
      icon="check"
      title="Nothing to retry"
      :body="HANDLING_EMPTY"
    />
    <UiSelectAll
      v-if="rows.length > 0"
      :model-value="selection.all.value"
      :indeterminate="selection.some.value"
      @update:model-value="selection.toggleAll"
    />
    <ul
      v-if="rows.length > 0"
      class="list m-0 grid list-none divide-y-[length:var(--border-hairline)] divide-line p-0"
    >
      <li v-for="row in rows" :key="`${String(row.release)}-${row.track}`">
        <UiListRow
          :to="{ name: 'release', params: { id: row.release } }"
          :thumb-url="row.thumbUrl"
          :artist="row.artist"
          :title="row.title"
          action="Try now"
          :action-disabled="bulk.running.value !== null"
          :density="density"
          keep-meta
          reveal-action
          :class="rowGrid"
          @action="retryOne.mutate(row)"
        >
          <template #pick>
            <UiCheckbox
              :model-value="selection.has(rowKey(row))"
              :label="`Select ${row.artist} — ${row.title} ${row.track}`"
              hide-label
              @update:model-value="(on) => selection.toggle(rowKey(row), on === true)"
            />
          </template>
          <template #meta>
            <span class="max-shell:whitespace-normal">{{ row.track }} · {{ handlingLine(row) }}</span>
          </template>
        </UiListRow>
      </li>
    </ul>
  </section>
</template>
