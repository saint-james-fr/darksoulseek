<script setup lang="ts">
import { useMutation } from "@tanstack/vue-query";
import { computed, ref } from "vue";

import { commands, type PickDto, type ReleaseView, type TrackPickDto, type TrackRow } from "@/shared/ipc";
import { useQualityBands } from "@/app/queries";
import { failureToast } from "@/shared/failure-toast";
import QualityBadge from "@/shared/QualityBadge.vue";
import { tierOfFile } from "@/shared/quality-tier";
import UiButton from "@/shared/ui/UiButton.vue";
import UiIcon from "@/shared/ui/UiIcon.vue";
import UiIconButton from "@/shared/ui/UiIconButton.vue";
import type { IconName } from "@/shared/ui/icons";
import UiMenuButton from "@/shared/ui/UiMenuButton.vue";
import type { MenuItem } from "@/shared/ui/menu";
import UiPill from "@/shared/ui/UiPill.vue";
import { useNarrow } from "@/shared/ui/use-narrow";

import { trackDetail, trackState } from "./candidate-text";
import { fileQuality } from "./file-quality";
import { missingTracks } from "./library-metrics";
import { belowFloorPicks } from "./take-anyway";

const { view, downloadingTrack } = defineProps<{
  view: ReleaseView;
  /** The one row whose pick is being queued; null when the release-level action is the busy one. */
  downloadingTrack: string | null;
}>();

const emit = defineEmits<{
  download: [pick: TrackPickDto];
  takeAnyway: [picks: PickDto[]];
  openSources: [index: number, position: string];
  deleteFromLibrary: [track: TrackRow];
  removeTrack: [track: TrackRow];
  manualSearch: [track: TrackRow];
}>();

const { bandFor } = useQualityBands();
const narrow = useNarrow();

const picks = computed(() => new Map(view.plan.picks.map((pick) => [pick.position, pick])));
const leftOut = computed(() => new Map(view.plan.leftOut.map((left) => [left.position, left.why] as const)));
const transfers = computed(
  () => new Map(view.activeTransfers.map((transfer) => [transfer.position, transfer])),
);

const missing = computed(() => missingTracks(view).length);

const rowIndex = (position: string) => view.tracks.findIndex((track) => track.position === position);

/** What the plan says for a track: a pick, or why there is none. */
const availability = (track: TrackRow) => {
  const reason = leftOut.value.get(track.position);
  if (reason === "below_floor") {
    return "below-floor" as const;
  }
  if (reason === "no_source") {
    return "no-source" as const;
  }
  return "pick" as const;
};

/** A transfer's file: the source it is coming from, aligned to this track. */
const transferFile = (track: TrackRow) => {
  const transfer = transfers.value.get(track.position);
  if (!transfer) {
    return null;
  }
  const index = rowIndex(track.position);
  const candidate = view.candidates.find(
    (each) => each.peer === transfer.peer && (each.tracks[index] ?? null) !== null,
  );
  return candidate?.tracks[index] ?? null;
};

const fileFor = (track: TrackRow) => {
  if (track.filed) {
    return null;
  }
  return picks.value.get(track.position)?.file ?? transferFile(track);
};

/** What the quality cell shows: the file, its tier for the badge's hue, and the floor verdict for a transfer. */
const qualityBadge = (track: TrackRow) => {
  const file = fileFor(track);
  return {
    show: file !== null,
    tier: tierOfFile(file),
    label: file ? fileQuality(file) : "",
    band: bandFor(tierOfFile(file)),
  };
};

const unverified = (track: TrackRow) => picks.value.get(track.position)?.verified === false;

const hasSources = (index: number) =>
  view.candidates.some((candidate) => (candidate.tracks[index] ?? null) !== null);

const canOpenSources = (track: TrackRow, index: number) => hasSources(index) && !track.filed && track.wanted;

const canSearchNow = (track: TrackRow) => track.huntMisses !== null && !track.filed && track.wanted;

const openSources = (track: TrackRow, index: number) => {
  emit("openSources", index, track.position);
};

const downloadRow = (track: TrackRow) => {
  const pick = picks.value.get(track.position);
  if (pick) {
    emit("download", pick);
  }
};

const takeAnyway = (track: TrackRow) => {
  const picked = belowFloorPicks(view, [track.position]);
  if (picked.length > 0) {
    emit("takeAnyway", picked);
  }
};

/** A refused row verb names its track. */
const refusal = (verb: "search" | "hunt") =>
  failureToast((position: string) => {
    const track = view.tracks.find((candidate) => candidate.position === position);
    return {
      key: `track-${verb}:${String(view.release.id)}:${position}`,
      title: `Could not ${verb === "hunt" ? "hunt" : "search for"} ${track?.title ?? position}`,
    };
  });

const searchNow = useMutation({
  mutationFn: (position: string) => commands.searchTrackNow(view.release.id, position),
  ...refusal("search"),
});
const searching = ref<string | null>(null);
const search = (position: string) => {
  searching.value = position;
  searchNow.mutate(position, {
    onSettled: () => {
      searching.value = null;
    },
  });
};

const huntTrack = useMutation({
  mutationFn: (position: string) => commands.huntTrack(view.release.id, position),
  ...refusal("hunt"),
});
const huntingTrack = ref<string | null>(null);
const huntUnwanted = (position: string) => {
  huntingTrack.value = position;
  huntTrack.mutate(position, {
    onSettled: () => {
      huntingTrack.value = null;
    },
  });
};

type Verb = {
  label: string;
  icon: IconName;
  busy: boolean;
  /** A fallback the row offers without pressing for it. */
  quiet?: true;
  belowFloor?: true;
  run: () => void;
};

/** The one thing a row can do now. A filed or moving track has none. */
const verbFor = (track: TrackRow): Verb | undefined => {
  if (track.filed || transfers.value.has(track.position)) {
    return undefined;
  }
  if (!track.wanted) {
    return {
      label: "Hunt",
      icon: "search",
      busy: huntingTrack.value === track.position,
      run: () => {
        huntUnwanted(track.position);
      },
    };
  }
  if (picks.value.has(track.position)) {
    return {
      label: "Download",
      icon: "download",
      busy: downloadingTrack === track.position,
      run: () => {
        downloadRow(track);
      },
    };
  }
  if (availability(track) === "below-floor") {
    return {
      label: "Take anyway",
      icon: "download",
      belowFloor: true,
      busy: downloadingTrack === track.position,
      run: () => {
        takeAnyway(track);
      },
    };
  }
  if (canSearchNow(track)) {
    return {
      label: "Search now",
      icon: "search",
      busy: searching.value === track.position,
      quiet: true,
      run: () => {
        search(track.position);
      },
    };
  }
  return undefined;
};

/** A phone row names only the exceptions: a filed track has its check, and a ready one has its download button. */
const phoneNote = (track: TrackRow) => {
  const detail = trackDetail(track, view.activeTransfers);
  const state = trackState(track, availability(track), view.activeTransfers);
  const expected = track.filed || (track.wanted && state.tone === "neutral");
  // The verb is only an icon here, so a file under the floor is always named, whatever the hunt is doing.
  if (verbFor(track)?.belowFloor) {
    return ["Below floor only", detail].filter(Boolean).join(" · ");
  }
  return detail ?? (expected ? undefined : state.label);
};

/** The line under the name: how long it is, and what the hunt or the retry ladder is doing. */
const subtitle = (track: TrackRow) => {
  const parts: string[] = [];
  if (track.durationSeconds !== null) {
    parts.push(duration(track));
  }
  const detail = trackDetail(track, view.activeTransfers);
  if (detail !== undefined) {
    parts.push(detail);
  }
  return parts.join(" · ");
};

const duration = (track: TrackRow) => {
  if (track.durationSeconds === null) {
    return "—";
  }
  const minutes = Math.floor(track.durationSeconds / 60);
  const seconds = String(track.durationSeconds % 60).padStart(2, "0");
  return `${String(minutes)}:${seconds}`;
};

const rows = computed(() =>
  view.tracks.map((track, index) => ({
    track,
    index,
    badge: qualityBadge(track),
    state: trackState(track, availability(track), view.activeTransfers),
    verb: verbFor(track),
    note: phoneNote(track),
  })),
);

/** The row's secondary verbs: the file, the row, or a search this app cannot run automatically. */
const rowMenu = (track: TrackRow): MenuItem[] => {
  const items: MenuItem[] = [{ key: "manual-search", label: "Manual search", icon: "search" }];
  // The desktop row opens its sources from the quality cell; a phone row has no cell to press.
  if (narrow.value && canOpenSources(track, rowIndex(track.position))) {
    items.unshift({ key: "sources", label: "See sources", icon: "list" });
  }
  if (track.filed) {
    items.push({
      key: "delete-library",
      label: "Delete file from library",
      icon: "trash",
      danger: true,
    });
  }
  const downloading = view.activeTransfers.some((transfer) => transfer.position === track.position);
  const remove: MenuItem = {
    key: "remove-track",
    label: "Remove track",
    icon: "x-circle",
    danger: true,
    disabled: downloading,
  };
  if (downloading) {
    remove.hint = "Cancel the download first";
  }
  items.push(remove);
  return items;
};

const chooseMenu = (track: TrackRow, key: string) => {
  switch (key) {
    case "sources":
      openSources(track, rowIndex(track.position));
      break;
    case "manual-search":
      emit("manualSearch", track);
      break;
    case "delete-library":
      emit("deleteFromLibrary", track);
      break;
    case "remove-track":
      emit("removeTrack", track);
      break;
    default:
      break;
  }
};
</script>

<template>
  <section class="tracklist" aria-labelledby="tracklist-title">
    <header class="tracklist-head-row">
      <h2 id="tracklist-title">Tracklist</h2>
      <span class="count">{{
        narrow && missing > 0
          ? `${String(missing)} missing`
          : `${String(view.tracks.length)} ${view.tracks.length === 1 ? "track" : "tracks"}`
      }}</span>
    </header>
    <p v-if="view.tracks.length === 0">
      {{
        view.release.status === "no_tracks"
          ? "Discogs lists no tracks for this release, or the tracklist hasn't been fetched yet."
          : "No tracks."
      }}
    </p>
    <ul
      v-else-if="narrow"
      class="m-0 grid list-none divide-y-[length:var(--border-hairline)] divide-line p-0"
      aria-labelledby="tracklist-title"
    >
      <li
        v-for="{ track, badge, verb, note } in rows"
        :key="track.position"
        class="grid min-h-(--size-tap) grid-cols-[2.5rem_minmax(0,1fr)_auto_auto] items-center gap-x-sm"
      >
        <span class="min-w-0 text-callout wrap-anywhere text-fg-2 tabular-nums">{{ track.position }}</span>
        <span class="grid min-w-0 gap-2xs py-xs">
          <span class="line-clamp-2" :class="track.wanted ? '' : 'text-fg-2'">{{ track.title }}</span>
          <span class="flex min-w-0 flex-wrap items-center gap-x-sm gap-y-2xs text-caption text-fg-2">
            <span v-if="track.durationSeconds !== null" class="tabular-nums">{{ duration(track) }}</span>
            <QualityBadge v-if="badge.show" :tier="badge.tier" :label="badge.label" :band="badge.band" />
            <span v-if="unverified(track)" class="unverified">unverified</span>
            <span v-if="note" class="min-w-0 truncate">{{ note }}</span>
          </span>
        </span>
        <span v-if="track.filed" class="grid size-(--size-tap) place-items-center text-ok">
          <UiIcon name="check" label="In library" />
        </span>
        <UiIconButton
          v-else-if="verb"
          :icon="verb.icon"
          :label="`${verb.label} ${track.position}`"
          :busy="verb.busy"
          @click="verb.run()"
        />
        <span v-else />
        <UiMenuButton
          :label="`More actions for ${track.position} — ${track.title}`"
          :items="rowMenu(track)"
          @select="(key: string) => chooseMenu(track, key)"
        />
      </li>
    </ul>
    <template v-else>
      <div class="tracklist-scroll">
        <div class="tracklist-head small muted" aria-hidden="true">
          <span class="position">#</span>
          <span class="title">Track</span>
          <span class="quality">Quality</span>
          <span class="state">State</span>
          <span class="row-actions" />
        </div>
        <ul class="rows" aria-labelledby="tracklist-title">
          <li
            v-for="{ track, index, badge, state, verb } in rows"
            :key="track.position"
            :class="{
              'is-filed': track.filed,
              'is-unwanted': !track.wanted,
            }"
          >
            <span class="position muted">{{ track.position }}</span>
            <span class="title" :title="track.title">
              <span class="name">{{ track.title }}</span>
              <span v-if="subtitle(track)" class="sub muted small">{{ subtitle(track) }}</span>
            </span>
            <button
              v-if="canOpenSources(track, index)"
              class="quality cell-button"
              :aria-label="`Sources and quality for ${track.position}`"
              @click="openSources(track, index)"
            >
              <template v-if="badge.show">
                <QualityBadge :tier="badge.tier" :label="badge.label" :band="badge.band" />
              </template>
              <span v-else class="muted small">—</span>
              <span v-if="unverified(track)" class="unverified" title="The file name is a fuzzy match">
                unverified
              </span>
            </button>
            <template v-else>
              <QualityBadge v-if="badge.show" :tier="badge.tier" :label="badge.label" :band="badge.band" />
              <span v-else class="quality muted small">—</span>
            </template>
            <span class="state" :title="state.label">
              <UiPill :tone="state.tone">
                {{ state.label }}
              </UiPill>
            </span>
            <span class="row-actions">
              <UiButton
                v-if="verb"
                size="sm"
                :variant="verb.quiet ? 'plain' : 'default'"
                :icon="verb.icon"
                :busy="verb.busy"
                @click="verb.run()"
              >
                {{ verb.label }}
              </UiButton>
              <UiMenuButton
                :label="`More actions for ${track.position} — ${track.title}`"
                :items="rowMenu(track)"
                @select="(key: string) => chooseMenu(track, key)"
              />
            </span>
          </li>
        </ul>
      </div>
    </template>
  </section>
</template>

<style scoped>
.tracklist-head-row {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: var(--space-md);
  margin-block-end: var(--space-sm);
}

.count {
  color: var(--color-fg-2);
  font-size: var(--font-size-callout);
}

.tracklist {
  display: grid;
  gap: var(--space-md);
  container-type: inline-size;
}

h2 {
  margin: 0;
  font-size: var(--font-size-title-3);
  line-height: var(--line-height-title-3);
}

/* The head and every row share one grid, so a column is a column. */
.tracklist-head,
.rows li {
  display: grid;
  grid-template-columns: 3.5rem minmax(0, 1fr) 8rem 10rem 11rem;
  align-items: center;
  gap: var(--space-md);
}

.muted {
  color: var(--color-fg-2);
}

.small {
  font-size: var(--font-size-caption);
  line-height: var(--line-height-caption);
}

.rows {
  margin: 0;
  padding: 0;
  list-style: none;
}

.rows li {
  min-height: var(--size-row);
  border-block-end: var(--border-hairline) solid var(--color-line);
}

.position,
.quality,
.state {
  min-width: 0;
}

.position {
  font-variant-numeric: tabular-nums;
}

/* Name and detail share a line when they fit; the detail drops under the name when the column is narrow. */
.title {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: var(--space-2xs) var(--space-sm);
  min-width: 0;
}

.sub {
  flex: none;
  white-space: nowrap;
}

.name {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* An unticked track steps back, but its state pill keeps full contrast. */
.rows li.is-unwanted .name {
  color: var(--color-fg-2);
}

/* Quality is a button: the whole cell is the way into the source list. */
.cell-button {
  display: flex;
  align-items: center;
  gap: var(--space-xs);
  min-width: 0;
  padding: 0;
  border: 0;
  background: none;
  color: var(--color-fg);
  font: inherit;
  text-align: start;
  text-decoration: underline;
  text-decoration-color: var(--color-hairline);
  text-underline-offset: 0.2em;
  cursor: pointer;
}

.cell-button:hover {
  text-decoration-color: var(--color-fg);
}

.quality {
  overflow: hidden;
  white-space: nowrap;
  text-overflow: ellipsis;
}

.unverified {
  flex: none;
  font-size: var(--font-size-caption);
  color: var(--color-warn);
}

/* A long retry sentence must not paint over the source column. The cell clips, the title keeps the sentence. */
.state {
  overflow: hidden;
}

.state :deep(.pill) {
  max-width: 100%;
  overflow: hidden;
  text-overflow: ellipsis;
}

.row-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: flex-end;
  gap: var(--space-xs);
  padding-inline-end: var(--space-md);
  opacity: 0;
  transition: opacity var(--duration-fast) var(--ease-out);
}

/* The button stays in the tab order; focusing it reveals the cell it lives in. An open menu holds focus in its
   teleported panel, so its trigger keeps the cell visible. */
.rows li:hover .row-actions,
.rows li:focus-within .row-actions,
.rows li:has([aria-expanded="true"]) .row-actions {
  opacity: 1;
}

/* The rows scroll inside their wrapper; the heading above them stays where the page put it. */
.tracklist-scroll {
  overflow-x: auto;
}

/* The six-column table scrolls inside the room the page gives it rather than crushing the columns. */
@container (width < 44rem) {
  .tracklist-head,
  .rows li {
    min-width: 44rem;
  }
}
</style>
