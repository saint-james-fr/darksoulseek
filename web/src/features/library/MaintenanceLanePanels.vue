<script setup lang="ts">
import { computed, ref, watch } from "vue";

import type { HealthRowDto } from "@/shared/ipc";
import UiButton from "@/shared/ui/UiButton.vue";
import type { Density } from "@/shared/ui/density";

import MaintenanceDupesPane from "./MaintenanceDupesPane.vue";
import MaintenanceExtraPane from "./MaintenanceExtraPane.vue";
import MaintenanceList from "./MaintenanceList.vue";
import MaintenanceOrphanPane from "./MaintenanceOrphanPane.vue";
import MaintenancePlan from "./MaintenancePlan.vue";
import MaintenanceSharedPane from "./MaintenanceSharedPane.vue";
import {
  maintenanceAuditMeta,
  maintenanceRowIsName,
  maintenanceRowIsTag,
  pathFileName,
} from "./maintenance-display";
import type { MaintenanceLane } from "./maintenance-lanes";
import { maintenanceFilesLabel } from "./maintenance-page-batch";
import {
  auditRowKey,
  copiesLabel,
  extraRowKey,
  missingRowKey,
  orphanRowKey,
  untrackedRowKey,
  type DupeGroup,
  type SharedFile,
} from "./maintenance-row-settle";
import type { MaintenancePageContext } from "./use-maintenance-page";

const { page } = defineProps<{
  lane: MaintenanceLane;
  page: MaintenancePageContext;
  density: Density;
}>();

const describeAudit = (row: HealthRowDto) => ({
  artist: row.artist,
  title: row.album,
  meta: maintenanceAuditMeta(row, page.displayPath(row.path)),
});

const releaseOf = (row: { release: number }) => row.release;

/** The finding each pane is about, found again in the lists: a pane closes with what it shows. */
const openGroup = ref<string>();
const dupeGroup = computed(
  () => page.duplicateGroups.value.find((group) => group.key === openGroup.value) ?? null,
);
const sharedFile = computed(
  () => page.sharedFiles.value.find((file) => file.key === openGroup.value) ?? null,
);
const describeCopies = (row: DupeGroup | SharedFile) =>
  "tracks" in row
    ? {
        title: pathFileName(row.path),
        meta: `One file for ${String(row.tracks.length)} tracks: ${row.tracks.map((track) => `${track.position} · ${track.title}`).join(", ")}`,
      }
    : { title: row.title, meta: copiesLabel(row) };
const extraFolder = ref<{ paths: string[] } | null>(null);
const orphanFolder = ref<string | null>(null);

watch(
  () => page.scanResult.value?.jsonPath,
  () => {
    openGroup.value = undefined;
    extraFolder.value = null;
    orphanFolder.value = null;
  },
);
</script>

<template>
  <MaintenanceList
    v-if="lane === 'names'"
    title="Name and tag fixes"
    :empty="{ title: 'Names look good', body: 'No rename or tag fixes in this scan.' }"
    :rows="page.rows.value"
    :row-key="auditRowKey"
    :describe="describeAudit"
    rows-are="Release"
    :cover-of="releaseOf"
    :density="density"
    :page="page"
  >
    Rename files or write tags so disk matches Discogs. Select rows for bulk actions.
    <template v-if="page.nameCount.value > 0" #headAction>
      <UiButton size="sm" :disabled="page.running.value" @click="page.startRename()">
        Rename all {{ maintenanceFilesLabel(page.nameCount.value) }}
      </UiButton>
    </template>
    <template #action="{ row }">
      <UiButton
        v-if="maintenanceRowIsName(row)"
        size="sm"
        :busy="page.isRowBusy(row)"
        @click="page.rename.mutate(row)"
        >Rename</UiButton
      >
      <UiButton
        v-else-if="maintenanceRowIsTag(row)"
        size="sm"
        :busy="page.isRowBusy(row)"
        @click="page.tag.mutate(row)"
        >Write tag</UiButton
      >
    </template>
  </MaintenanceList>

  <MaintenanceList
    v-else-if="lane === 'broken'"
    title="Broken files"
    :empty="{
      title: 'No broken files',
      body: page.libraryHandoff.value
        ? 'Every file still in your library can be read.'
        : 'Every filed track in this scan has a file that can be read.',
    }"
    :rows="page.brokenRows.value"
    :row-key="auditRowKey"
    :describe="describeAudit"
    rows-are="Release"
    :cover-of="releaseOf"
    :density="density"
    :page="page"
  >
    These tracks are marked as in your library, but their file
    {{ page.libraryHandoff.value ? "cannot be read" : "is missing or cannot be read" }}.
    <template #action="{ row }">
      <UiButton size="sm" :busy="page.isRowBusy(row)" @click="page.clearStale.mutate(row)">
        Clear reference
      </UiButton>
    </template>
  </MaintenanceList>

  <MaintenanceList
    v-else-if="lane === 'missing'"
    title="Rescue missing tracks"
    :empty="{
      title: 'Nothing to rescue',
      body: 'Scan again after you add or move audio in an album folder. Check Extra in folder if files sit beside tracked tracks.',
    }"
    :rows="page.missingOnDisk.value"
    :row-key="(row) => missingRowKey(row.path)"
    :describe="(row) => ({ title: row.title, meta: `${row.position} · ${page.displayPath(row.path)}` })"
    rows-are="Track"
    :cover-of="releaseOf"
    :density="density"
    :page="page"
  >
    Audio already in the album folder for a track still marked missing in your catalog. Link it so hunts and
    transfers can see the file. Also check <strong>Extra in folder</strong> when the rescue list is empty.
    <template v-if="page.missingOnDisk.value.length > 1" #headAction>
      <UiButton size="sm" :disabled="page.running.value" @click="page.startFileAll()">
        File all {{ maintenanceFilesLabel(page.missingOnDisk.value.length) }}
      </UiButton>
    </template>
    <template #action="{ row }">
      <UiButton size="sm" :busy="page.filingPath.value === row.path" @click="page.fileIt.mutate(row)">
        Link to catalog
      </UiButton>
    </template>
  </MaintenanceList>

  <MaintenanceList
    v-else-if="lane === 'untracked'"
    title="Files no track points at"
    :empty="{
      title: 'No loose files',
      body: 'Every audio file inside used album folders is tied to a track.',
    }"
    :rows="page.untracked.value"
    :row-key="(row) => untrackedRowKey(row.path)"
    :describe="(row) => ({ title: pathFileName(row.path), meta: page.displayPath(row.path) })"
    rows-are="File"
    :density="density"
    :page="page"
  >
    Loose audio inside album folders you already use — not tied to any track on that release. For whole
    folders with zero filed tracks, see <strong>Orphan folders</strong>. Deletions are written to the
    <button
      type="button"
      class="report-link cursor-pointer border-0 bg-transparent p-0 text-callout text-link underline [font:inherit]"
      @click="void page.openPathLog('deletes')"
    >
      deletion log</button
    >.
    <template #action="{ row }">
      <UiButton
        size="sm"
        variant="danger"
        :busy="page.remove.isPending.value && page.remove.variables.value === row.path"
        @click="void page.confirmDelete(row.path)"
        >Delete</UiButton
      >
    </template>
  </MaintenanceList>

  <MaintenanceList
    v-else-if="lane === 'orphans'"
    title="Album folders with no filed tracks"
    :empty="{ title: 'No orphan folders', body: 'Every album folder on disk has at least one filed track.' }"
    :rows="page.orphanFolders.value"
    :row-key="(row) => orphanRowKey(row.folder)"
    :describe="(row) => ({ title: pathFileName(row.folder), meta: page.displayPath(row.folder) })"
    :density="density"
    :page="page"
  >
    Entire album folders on disk with no catalog track filed yet (legacy rips or imports). Unlike
    <strong>Untracked</strong>, these are whole folders — not stray files inside a release you already use.
    <template #action="{ row }">
      <UiButton size="sm" @click="orphanFolder = row.folder"> Map to Discogs </UiButton>
    </template>
  </MaintenanceList>

  <MaintenanceList
    v-else-if="lane === 'extra'"
    title="Folders holding more than the index knows"
    :empty="{
      title: 'No extra copies',
      body: 'Folder file counts match what the catalog tracks for each album.',
    }"
    :rows="page.view.value?.extraCopies ?? []"
    :row-key="(row) => extraRowKey(row.folder)"
    :describe="
      (row) => ({
        title: pathFileName(row.folder),
        meta: `${row.onDisk} on disk · ${row.indexed} tracked · ${row.untracked} untracked · ${page.displayPath(row.folder)}`,
      })
    "
    :density="density"
    :page="page"
  >
    More audio on disk than the catalog tracks for that album. Review files, or check the Discogs tracklist.
    <template #action="{ row }">
      <div class="act-stack flex flex-col items-end gap-xs">
        <UiButton
          v-if="(row.untrackedPaths?.length ?? 0) > 0"
          size="sm"
          @click="extraFolder = { paths: row.untrackedPaths ?? [] }"
        >
          Review files
        </UiButton>
        <UiButton size="sm" :busy="page.check.isPending.value" @click="page.check.mutate(row.release)">
          Check tracklist
        </UiButton>
        <UiButton
          v-if="page.checkOf(row.release)?.differs"
          size="sm"
          :busy="page.refreshTracklist.isPending.value"
          @click="page.refreshTracklist.mutate(row.release)"
        >
          Refresh tracklist
        </UiButton>
      </div>
    </template>
    <template #below="{ row }">
      <p v-if="page.checkOf(row.release)" class="note extra-check m-0 px-md pb-sm text-callout text-fg-2">
        {{ page.checkOf(row.release)?.text }}
      </p>
    </template>
  </MaintenanceList>

  <MaintenanceList
    v-else-if="lane === 'dupes'"
    title="Duplicate copies"
    :empty="{ title: 'No duplicate copies', body: 'Each track in this scan points at a single filed file.' }"
    :rows="[...page.sharedFiles.value, ...page.duplicateGroups.value]"
    :row-key="(row) => row.key"
    :describe="describeCopies"
    :density="density"
    :page="page"
  >
    One track, more than one filed file. Open a group, choose the keeper, then drop the rest in one step — not
    part of bulk apply.
    <template v-if="page.sharedFiles.value.length > 0">
      Some tracks also share one file: choose which of them it belongs to.
    </template>
    <template #action="{ row }">
      <UiButton size="sm" @click="openGroup = row.key">
        {{ "tracks" in row ? "Choose track" : "Review copies" }}
      </UiButton>
    </template>
  </MaintenanceList>

  <MaintenancePlan v-else :page="page" />

  <MaintenanceDupesPane :group="dupeGroup" :page="page" @close="openGroup = undefined" />
  <MaintenanceSharedPane :file="sharedFile" :page="page" @close="openGroup = undefined" />
  <MaintenanceExtraPane :folder="extraFolder" :page="page" @close="extraFolder = null" />
  <MaintenanceOrphanPane :folder="orphanFolder" :page="page" @close="orphanFolder = null" />
</template>
