<script setup lang="ts">
import { useQuery } from "@tanstack/vue-query";
import { computed, ref, watch } from "vue";
import { useRouter } from "vue-router";

import { needsYouQuery } from "@/app/queries";
import type { BulkWords } from "@/shared/bulk-outcome";
import { commands, confirmAction } from "@/shared/ipc";
import { notify } from "@/shared/notify";
import { compareReleaseRows, parseSortParam, sortOptionsForFields } from "@/shared/release-sort";
import UiButton from "@/shared/ui/UiButton.vue";
import UiCheckbox from "@/shared/ui/UiCheckbox.vue";
import UiDensityControl from "@/shared/ui/UiDensityControl.vue";
import UiEmptyState from "@/shared/ui/UiEmptyState.vue";
import UiFilterRow from "@/shared/ui/UiFilterRow.vue";
import UiListRow from "@/shared/ui/UiListRow.vue";
import UiLoadError from "@/shared/ui/UiLoadError.vue";
import UiPageHeader from "@/shared/ui/UiPageHeader.vue";
import UiSelectAll from "@/shared/ui/UiSelectAll.vue";
import UiSelectionBar from "@/shared/ui/UiSelectionBar.vue";
import UiSkeleton from "@/shared/ui/UiSkeleton.vue";
import UiSortControl from "@/shared/ui/UiSortControl.vue";
import type { SelectOption } from "@/shared/ui/UiSelect.vue";
import UiTextField from "@/shared/ui/UiTextField.vue";
import { densityVars, useDensity } from "@/shared/ui/density";
import { useBulkAction } from "@/shared/ui/use-bulk-action";
import { useSelection } from "@/shared/ui/use-selection";
import { waitingReasons } from "@/shared/waiting-files";

import type { LaneRow } from "./lane-text";
import { defaultLane, isLaneName, lanes, type LaneName, rowsForLane, trackLine } from "./lane-text";

const props = defineProps<{
  /** The lane the address names; `undefined` for `/needs-you`, which lands on the first lane with work in it. */
  lane?: string;
}>();

const router = useRouter();
const needsYou = useQuery(needsYouQuery);
const view = computed(() => needsYou.data.value);

/**
 * One lane per address, as the reference app has it: a lane is a list you work through and come back to, so it needs
 * a URL the palette, Help and a bookmark can all point at. A named lane stays the page's lane even when it is empty —
 * its own empty state is what the address is for. An address naming no lane lands on the first lane with a row.
 */
const current = computed((): LaneName | null => {
  const named = props.lane;
  if (named !== undefined && isLaneName(named)) {
    return named;
  }
  return view.value ? defaultLane(view.value) : null;
});

watch(
  [current, () => props.lane],
  ([lane]) => {
    if (lane === null || lane === props.lane) {
      return;
    }
    void router.replace({ name: "needs-you", params: { lane } });
  },
  { immediate: true },
);

const rows = computed(() => (view.value && current.value ? rowsForLane(view.value, current.value) : []));

const info = computed(() => (current.value ? lanes[current.value] : null));

/** Filtering and ordering are view state, not addresses: a lane already has its own, and these change per visit. */
const filter = ref("");
const order = ref("default");
const density = useDensity();

const ORDER_OPTIONS = [
  { value: "default", label: "Most urgent first" },
  ...sortOptionsForFields(["searched", "artist", "title"]),
] as const satisfies readonly SelectOption<string>[];

/** What the lane lists, narrowed by the filter and re-ordered without moving the lane's own urgency order. */
const shown = computed(() => {
  const needle = filter.value.trim().toLowerCase();
  const matches =
    needle === ""
      ? rows.value
      : rows.value.filter(
          (row) => row.artist.toLowerCase().includes(needle) || row.title.toLowerCase().includes(needle),
        );
  if (order.value === "default") {
    return matches;
  }
  const choice = parseSortParam(order.value);
  if (choice === null) {
    return matches;
  }
  return [...matches].sort((left, right) => compareReleaseRows(left, right, choice.sort, choice.direction));
});

/** What the waiting files wait for, said once above the rows that share it. */
const reasons = computed(() =>
  current.value === "waiting_to_file" ? waitingReasons(shown.value.flatMap((row) => row.waiting)) : [],
);

/** Only a library with nothing in it at all is "nothing needs you"; an empty lane says what empty means here. */
const libraryIsEmpty = computed(() => view.value !== undefined && view.value.rows.length === 0);

/** The "No source" lane's actions: retry the release, pause its hunt, or never hunt it. */
type Command = "hunt" | "stop" | "skip";
const COMMAND_LABEL: Record<Command, string> = { hunt: "Hunt again", stop: "Stop", skip: "Skip" };
/** A row that was acted on leaves the lane, so the toast is the only thing left to say what happened to it. */
const DONE: Record<Command, BulkWords & { title: string; failed: string }> = {
  hunt: {
    one: "release",
    many: "releases",
    done: "hunting again",
    title: "Hunting again",
    failed: "hunt again for",
  },
  stop: { one: "hunt", many: "hunts", done: "stopped", title: "Hunt stopped", failed: "stop the hunt for" },
  skip: { one: "release", many: "releases", done: "skipped", title: "Release skipped", failed: "skip" },
};
const nameOf = (row: LaneRow) => `${row.artist} — ${row.title}`;
const send = async (row: LaneRow, command: Command) => {
  switch (command) {
    case "hunt":
      for (const position of row.tracks) {
        await commands.searchTrackNow(row.release, position);
      }
      break;
    case "stop":
      await commands.stopHunt(row.release);
      break;
    case "skip":
      await commands.skipRelease(row.release);
      break;
    default: {
      const unhandled: never = command;
      return unhandled;
    }
  }
};

const acting = ref<number | null>(null);
const act = async (row: LaneRow, command: Command) => {
  const failure = `needs-you-${command}:${String(row.release)}`;
  acting.value = row.release;
  notify.dismiss(failure);
  try {
    await send(row, command);
    notify.success(DONE[command].title, { description: nameOf(row), key: `needs-you-${command}` });
  } catch (error) {
    notify.failure(`Could not ${DONE[command].failed} ${nameOf(row)}`, error, { key: failure });
  } finally {
    acting.value = null;
  }
};

/** Only the lanes whose rows have a verb of their own can be ticked: the others are decided on the release page. */
const selectable = computed(() => current.value === "not_found_yet" || current.value === "out_of_retries");
const selection = useSelection(
  () => (selectable.value ? shown.value.map((row) => row.release) : []),
  () => current.value,
);
const bulk = useBulkAction({ drop: selection.drop });

const sendSelected = async (command: Command) => {
  const picked = shown.value.filter((row) => selection.has(row.release));
  const releases = picked.length === 1 ? "1 release" : `${String(picked.length)} releases`;
  if (
    command === "skip" &&
    !(await confirmAction(
      `Skip ${releases}? ${picked.length === 1 ? "Its" : "Their"} tracks will no longer be hunted.`,
    ))
  ) {
    return;
  }
  void bulk.run(
    COMMAND_LABEL[command],
    DONE[command],
    picked.map((row) => ({
      keys: [row.release],
      label: nameOf(row),
      send: () => send(row, command),
    })),
  );
};

/** The shared row, with Needs you's tracks. A lane with several actions puts them under the record on a phone. */
const rowGrid = computed(() =>
  selectable.value
    ? "grid-cols-[2rem_var(--cover-size)_minmax(0,1fr)_auto] max-shell:grid-cols-[2.75rem_var(--size-row-compact)_minmax(0,1fr)]"
    : "grid-cols-[var(--cover-size)_minmax(0,1fr)_auto] max-shell:grid-cols-[var(--size-row-compact)_minmax(0,1fr)]",
);
</script>

<template>
  <section
    class="needs-you grid gap-lg"
    :class="densityVars(density)"
    aria-labelledby="needs-you-title"
    :aria-busy="needsYou.isPending.value"
  >
    <UiPageHeader
      eyebrow="Needs you"
      :title="info?.label ?? 'Needs you'"
      title-id="needs-you-title"
      :description="info?.why"
    />
    <UiSkeleton v-if="needsYou.isPending.value" shape="row" :lines="3" />
    <UiLoadError
      v-else-if="needsYou.isError.value && !needsYou.data.value"
      title="Could not load Needs you"
      @retry="needsYou.refetch()"
    />
    <UiEmptyState
      v-else-if="libraryIsEmpty"
      icon="check"
      title="Nothing needs you"
      body="Failures the app can retry stay in the library; only decisions land here."
    />
    <template v-else-if="view && current && info">
      <!-- One filter and one order fit one line; narrow, the order takes its own. -->
      <UiFilterRow v-if="rows.length > 0" label="Needs you filters">
        <UiTextField
          v-model="filter"
          label="Filter by artist or title"
          hide-label
          type="search"
          size="sm"
          placeholder="Filter"
          autocorrect="off"
          autocapitalize="off"
          spellcheck="false"
        />
        <UiSortControl v-model="order" class="order" label="Sort by" :options="ORDER_OPTIONS">
          <UiDensityControl v-model="density" />
        </UiSortControl>
      </UiFilterRow>

      <UiSelectionBar :count="selection.size.value" @clear="selection.clear()">
        <UiButton
          variant="primary"
          size="sm"
          :busy="bulk.running.value === COMMAND_LABEL.hunt"
          :disabled="bulk.running.value !== null"
          @click="sendSelected('hunt')"
          >Hunt again</UiButton
        >
        <UiButton
          v-if="current === 'not_found_yet'"
          size="sm"
          :busy="bulk.running.value === COMMAND_LABEL.stop"
          :disabled="bulk.running.value !== null"
          @click="sendSelected('stop')"
          >Stop</UiButton
        >
        <UiButton
          variant="plain"
          size="sm"
          class="max-shell:min-h-(--size-tap) max-shell:min-w-(--size-tap)"
          :busy="bulk.running.value === COMMAND_LABEL.skip"
          :disabled="bulk.running.value !== null"
          @click="sendSelected('skip')"
          >Skip</UiButton
        >
      </UiSelectionBar>
      <UiEmptyState v-if="rows.length === 0" icon="check" :title="info.emptyTitle" :body="info.empty" />
      <!-- A filter that matches nothing is not an empty lane: say which, and offer the way back. -->
      <UiEmptyState
        v-else-if="shown.length === 0"
        icon="search"
        title="Nothing matches"
        body="No release in this list has that name."
      >
        <UiButton size="sm" @click="filter = ''">Clear filter</UiButton>
      </UiEmptyState>
      <UiSelectAll
        v-if="selectable && shown.length > 0"
        :model-value="selection.all.value"
        :indeterminate="selection.some.value"
        @update:model-value="selection.toggleAll"
      />
      <p v-for="reason in reasons" :key="reason" class="m-0 text-callout">{{ reason }}</p>
      <ul
        v-if="shown.length > 0"
        class="lane-rows m-0 grid list-none divide-y-[length:var(--border-hairline)] divide-line p-0"
        :aria-label="info.label"
      >
        <li v-for="row in shown" :key="`${String(row.release)}-${row.tracks.join('-')}`">
          <UiListRow
            :to="{ name: 'release', params: { id: row.release } }"
            :thumb-url="row.thumbUrl"
            :artist="row.artist"
            :title="row.title"
            :meta="trackLine(row, current)"
            :density="density"
            reveal-action
            stack-action
            :class="rowGrid"
          >
            <template v-if="selectable" #pick>
              <UiCheckbox
                :model-value="selection.has(row.release)"
                :label="`Select ${row.artist} — ${row.title}`"
                hide-label
                @update:model-value="(on) => selection.toggle(row.release, on === true)"
              />
            </template>
            <template v-if="current === 'not_found_yet' || current === 'out_of_retries'" #trailing>
              <span class="flex gap-xs max-shell:gap-lg">
                <UiButton
                  size="sm"
                  :busy="acting === row.release"
                  :disabled="bulk.running.value !== null"
                  @click.prevent.stop="act(row, 'hunt')"
                  >Hunt again</UiButton
                >
                <UiButton
                  v-if="current === 'not_found_yet'"
                  size="sm"
                  :disabled="bulk.running.value !== null"
                  @click.prevent.stop="act(row, 'stop')"
                  >Stop</UiButton
                >
                <UiButton
                  variant="plain"
                  size="sm"
                  class="max-shell:min-h-(--size-tap)"
                  :disabled="bulk.running.value !== null"
                  @click.prevent.stop="act(row, 'skip')"
                  >Skip</UiButton
                >
              </span>
            </template>
          </UiListRow>
        </li>
      </ul>
    </template>
  </section>
</template>
