<script setup lang="ts">
import { keepPreviousData, useMutation, useQuery, useQueryClient } from "@tanstack/vue-query";
import { computed } from "vue";
import { useRoute } from "vue-router";

import { releaseKeys, transfersDetailsKey } from "@/app/queries";
import { commands, type ActiveTransferLineDto } from "@/shared/ipc";
import { failureToast } from "@/shared/failure-toast";
import { notify } from "@/shared/notify";
import UiButton from "@/shared/ui/UiButton.vue";
import UiDensityControl from "@/shared/ui/UiDensityControl.vue";
import UiEmptyState from "@/shared/ui/UiEmptyState.vue";
import UiListRow from "@/shared/ui/UiListRow.vue";
import UiLoadError from "@/shared/ui/UiLoadError.vue";
import UiPageHeader from "@/shared/ui/UiPageHeader.vue";
import UiCheckbox from "@/shared/ui/UiCheckbox.vue";
import UiProgress from "@/shared/ui/UiProgress.vue";
import UiSelectAll from "@/shared/ui/UiSelectAll.vue";
import UiSelectionBar from "@/shared/ui/UiSelectionBar.vue";
import UiSkeleton from "@/shared/ui/UiSkeleton.vue";
import UiTabRow, { type TabItem } from "@/shared/ui/UiTabRow.vue";
import { useDensity } from "@/shared/ui/density";
import { useBulkAction } from "@/shared/ui/use-bulk-action";
import { useSelection } from "@/shared/ui/use-selection";
import { transferLine, transferProgress } from "@/shared/transfer-text";

import {
  inTab,
  isTransferTab,
  narrowestTab,
  TAB_ORDER,
  type TransferTab,
  tabEmpty,
  tabText,
} from "./transfers-url";

const route = useRoute();
const density = useDensity();

/** The open tab. In the address, so a link to "what failed" or Back to where you were both work. */
const activeTab = computed((): TransferTab => {
  const named = route.query.tab;
  return typeof named === "string" && isTransferTab(named) ? named : "downloading";
});

/**
 * One command for every in-flight file (issue #78 P3). The old path listed transferring releases then
 * N× `get_release` for `activeTransfers`; a notice storm made that the worst N+1 in the app.
 */
const details = useQuery({
  queryKey: transfersDetailsKey,
  queryFn: () => commands.listActiveTransfers(),
  placeholderData: keepPreviousData,
});

const lines = computed((): ActiveTransferLineDto[] => details.data.value ?? []);

/** The counts are transfers, not releases: "2 queued" means two files waiting at a peer. */
const counts = computed((): Record<TransferTab, number> => {
  const count = (tab: TransferTab) => lines.value.filter((line) => inTab(line.transfer.state, tab)).length;
  return { downloading: count("downloading"), queued: count("queued") };
});

const shown = computed(() =>
  lines.value.filter((line) => narrowestTab(line.transfer.state) === activeTab.value),
);

/** Cancel one file; its siblings keep running. */
const client = useQueryClient();
const refresh = () => {
  void client.invalidateQueries({ queryKey: transfersDetailsKey });
  void client.invalidateQueries({ queryKey: releaseKeys.lists() });
};
const sendCancel = (line: ActiveTransferLineDto) =>
  commands.cancelTransfer(line.release.id, line.transfer.position);
const lineKey = (line: ActiveTransferLineDto) => `${String(line.release.id)}-${line.transfer.position}`;
const lineName = (line: ActiveTransferLineDto) =>
  `${line.release.artist} — ${line.release.title} ${line.transfer.position}`;
const cancel = useMutation({
  mutationFn: sendCancel,
  ...failureToast((line: ActiveTransferLineDto) => ({
    key: `transfer-cancel:${lineKey(line)}`,
    title: `Could not cancel ${lineName(line)}`,
  })),
  onSuccess: (_result, line) => {
    refresh();
    notify.success("Download cancelled", { description: lineName(line), key: "transfer-cancel" });
  },
});

const selection = useSelection(
  () => shown.value.map(lineKey),
  () => activeTab.value,
);
const bulk = useBulkAction({ drop: selection.drop, settled: refresh });

const cancelSelected = () =>
  bulk.run(
    "Cancel",
    { one: "download", many: "downloads", done: "cancelled" },
    shown.value
      .filter((line) => selection.has(lineKey(line)))
      .map((line) => ({
        keys: [lineKey(line)],
        label: lineName(line),
        send: () => sendCancel(line),
      })),
  );

/** The states as the shared tab row: each its own address, each with its file count. */
const tabItems = computed((): TabItem[] =>
  TAB_ORDER.map((tab) => ({
    key: tab,
    label: tabText[tab],
    to: { name: "transfers", query: { tab } },
    count: counts.value[tab],
  })),
);

const empty = computed(() => tabEmpty[activeTab.value]);
/** Skeleton only when there is nothing to show yet — not on every background refetch. */
const loading = computed(() => details.isPending.value && details.data.value === undefined);
/**
 * Full-page error only with no usable payload (same posture as ReleasePage). A notice-storm refetch that
 * fails while previous data is still in the cache must not replace Queued with an error.
 */
const loadFailed = computed(() => details.isError.value && details.data.value === undefined);

/** The shared row: pick, cover, the record and the transfer reason, then the one action. */
const rowGrid =
  "grid-cols-[2rem_var(--cover-size)_minmax(0,1fr)_auto] max-shell:grid-cols-[2.75rem_var(--size-row-compact)_minmax(0,1fr)_auto]";
</script>

<template>
  <section
    class="transfers grid gap-lg"
    :class="
      density === 'compact' ? '[--cover-size:var(--size-row-compact)]' : '[--cover-size:var(--size-row)]'
    "
    aria-labelledby="transfers-title"
    :aria-busy="loading"
  >
    <UiPageHeader
      eyebrow="Hunt"
      title="Transfers"
      title-id="transfers-title"
      description="What is moving, and what is waiting at a peer."
    >
      <template #actions>
        <UiDensityControl v-model="density" />
      </template>
    </UiPageHeader>
    <UiTabRow :tabs="tabItems" :current="activeTab" label="Transfer state" />
    <UiSelectionBar :count="selection.size.value" @clear="selection.clear()">
      <UiButton
        size="sm"
        :busy="bulk.running.value !== null"
        :disabled="bulk.running.value !== null"
        @click="cancelSelected"
        >Cancel selected</UiButton
      >
    </UiSelectionBar>
    <UiSkeleton v-if="loading" shape="text" :lines="4" />
    <UiLoadError v-else-if="loadFailed" title="Could not load transfers" @retry="details.refetch()" />
    <UiEmptyState v-else-if="shown.length === 0" icon="download" :title="empty.title" :body="empty.body" />
    <UiSelectAll
      v-if="!loading && !loadFailed && shown.length > 0"
      :model-value="selection.all.value"
      :indeterminate="selection.some.value"
      @update:model-value="selection.toggleAll"
    />
    <TransitionGroup
      v-if="!loading && !loadFailed && shown.length > 0"
      tag="ul"
      name="transfer-row"
      class="list m-0 grid list-none divide-y-[length:var(--border-hairline)] divide-line p-0"
    >
      <li v-for="line in shown" :key="`${String(line.release.id)}-${line.transfer.position}`">
        <UiListRow
          :to="{ name: 'release', params: { id: line.release.id } }"
          :thumb-url="line.release.thumbUrl"
          :artist="line.release.artist"
          :title="line.release.title"
          :density="density"
          keep-meta
          reveal-action
          :class="rowGrid"
        >
          <template #pick>
            <UiCheckbox
              :model-value="selection.has(lineKey(line))"
              :label="`Select ${lineName(line)}`"
              hide-label
              @update:model-value="(on) => selection.toggle(lineKey(line), on === true)"
            />
          </template>
          <template #meta>
            <span class="flex min-w-0 items-center gap-md max-shell:flex-wrap">
              <span class="min-w-0 truncate max-shell:whitespace-normal">{{
                transferLine(line.transfer)
              }}</span>
              <!-- Only once bytes are moving: a queued file has no percentage, and an indeterminate rail beside
                   "Queued at peer" reads as stalled progress. The line's own words say what it is waiting for. -->
              <UiProgress
                v-if="line.transfer.state.kind === 'in_progress'"
                variant="bar"
                class="w-[120px] shrink-0 max-shell:w-full"
                :label="`${line.transfer.position} from ${line.transfer.peer}`"
                :value="transferProgress(line.transfer)?.value"
                :max="transferProgress(line.transfer)?.max"
              />
            </span>
          </template>
          <template #trailing>
            <UiButton
              size="sm"
              variant="plain"
              class="max-shell:min-h-(--size-tap) max-shell:min-w-(--size-tap)"
              :disabled="cancel.isPending.value || bulk.running.value !== null"
              @click.prevent.stop="cancel.mutate(line)"
              >Cancel</UiButton
            >
          </template>
        </UiListRow>
      </li>
    </TransitionGroup>
  </section>
</template>

<style scoped>
/* A file finishing or failing should not vanish from under the eye: it fades and lifts first, then the list
   reflows. The row keeps its space while it leaves, so the rows below only move once it is invisible. */
.transfer-row-leave-active,
.transfer-row-enter-active {
  transition:
    opacity var(--duration-normal) var(--ease-out),
    transform var(--duration-normal) var(--ease-out);
}

.transfer-row-leave-to {
  opacity: 0;
  transform: translateX(-6px);
}

.transfer-row-enter-from {
  opacity: 0;
  transform: translateX(6px);
}
</style>
