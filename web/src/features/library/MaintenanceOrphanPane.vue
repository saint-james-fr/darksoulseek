<script setup lang="ts">
import { useMutation } from "@tanstack/vue-query";
import { ref, watch } from "vue";
import { useRouter } from "vue-router";

import DiscogsTitleField from "@/shared/DiscogsTitleField.vue";
import { failureToast } from "@/shared/failure-toast";
import { commands, type MatchDto, type ScopeDto } from "@/shared/ipc";
import { notify } from "@/shared/notify";
import UiButton from "@/shared/ui/UiButton.vue";
import UiChoiceCard from "@/shared/ui/UiChoiceCard.vue";
import UiSidePane from "@/shared/ui/UiSidePane.vue";

import { pathFileName } from "./maintenance-display";
import type { MaintenancePageContext } from "./use-maintenance-page";

const props = defineProps<{ folder: string | null; page: MaintenancePageContext }>();

const emit = defineEmits<{ close: [] }>();

const router = useRouter();

const SCOPES = [
  { value: "collection", title: "Collection" },
  { value: "wantlist", title: "Wantlist" },
  { value: "other", title: "Other" },
] as const;

const artist = ref("");
const title = ref("");
const selected = ref<MatchDto | null>(null);
const scope = ref<ScopeDto>("other");

/** A folder is usually named "Artist - Title". */
watch(
  () => props.folder,
  (folder) => {
    const [first = "", ...rest] = pathFileName(folder ?? "").split(" - ");
    artist.value = rest.length === 0 ? "" : first.trim();
    title.value = rest.length === 0 ? first : rest.join(" - ").trim();
    selected.value = null;
    scope.value = "other";
  },
);

/** Typing another title is looking for another release: the one picked before must not be adopted for it. */
const retitle = (typed: string) => {
  title.value = typed;
  selected.value = null;
};

const select = (match: MatchDto) => {
  selected.value = match;
  artist.value = match.artist;
  title.value = match.title;
};

type Adoption = { folder: string; discogsRelease: number; scope: ScopeDto };

const adopt = useMutation({
  mutationFn: (args: Adoption) => commands.adoptOrphanFolder(args.folder, args.discogsRelease, args.scope),
  ...failureToast(({ folder }: Adoption) => ({
    key: `maintenance-adopt:${folder}`,
    title: `Could not adopt ${pathFileName(folder)}`,
  })),
  onSuccess: ({ release }, { folder }) => {
    notify.success("Folder adopted", { key: "maintenance-adopt", description: pathFileName(folder) });
    props.page.completeOrphan(folder);
    emit("close");
    void router.push({ name: "release", params: { id: String(release) } });
  },
});

const adoptSelected = () => {
  if (props.folder !== null && selected.value !== null) {
    adopt.mutate({ folder: props.folder, discogsRelease: selected.value.discogs, scope: scope.value });
  }
};
</script>

<template>
  <UiSidePane
    :open="folder !== null"
    title="Map orphan folder"
    subtitle="Search Discogs, pick where the release lives, then file the audio already in this folder."
    @close="emit('close')"
  >
    <template v-if="folder !== null">
      <p class="folder-path">{{ page.displayPath(folder) }}</p>
      <DiscogsTitleField
        browse
        :model-value="title"
        :artist="artist"
        :selected="selected"
        @update:model-value="retitle"
        @select="select"
      />
      <div class="scope-field" role="radiogroup" aria-label="Where shall this land?">
        <p class="scope-legend">Where shall this land?</p>
        <div class="scope-choices">
          <UiChoiceCard
            v-for="choice in SCOPES"
            :key="choice.value"
            role="radio"
            :title="choice.title"
            :selected="scope === choice.value"
            :aria-checked="scope === choice.value"
            @select="scope = choice.value"
          />
        </div>
      </div>
    </template>
    <template v-if="folder !== null" #footer>
      <UiButton
        size="sm"
        variant="primary"
        :disabled="selected === null"
        :busy="adopt.isPending.value"
        @click="adoptSelected"
      >
        Adopt folder
      </UiButton>
    </template>
  </UiSidePane>
</template>

<style scoped>
.folder-path {
  margin: 0;
  color: var(--color-fg-2);
  font-size: var(--font-size-callout);
  line-height: var(--line-height-body);
  overflow-wrap: anywhere;
}

.scope-field {
  display: grid;
  gap: var(--space-sm);
  margin: 0;
}

.scope-legend {
  margin: 0;
  color: var(--color-fg);
  font-size: var(--font-size-callout);
  font-weight: var(--font-weight-medium);
  line-height: var(--line-height-body);
}

.scope-choices {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: var(--space-sm);
}
</style>
