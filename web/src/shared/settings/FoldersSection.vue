<script setup lang="ts">
import { useQueryClient } from "@tanstack/vue-query";
import { computed, ref, watch } from "vue";

import { commands, type EngineModeDto, type FoldersDto, inShell, pickFolder } from "@/shared/ipc";
import { notify } from "@/shared/notify";
import UiButton from "@/shared/ui/UiButton.vue";
import UiSection from "@/shared/ui/UiSection.vue";
import UiSettingsGroup from "@/shared/ui/UiSettingsGroup.vue";
import UiSettingsRow from "@/shared/ui/UiSettingsRow.vue";
import UiSwitch from "@/shared/ui/UiSwitch.vue";
import UiTextField from "@/shared/ui/UiTextField.vue";
import UiVisuallyHidden from "@/shared/ui/UiVisuallyHidden.vue";

import { rewriteFiledPaths, rewriting, unfinishedMoves } from "./library-rewrite";
import { useSettingsMutation } from "./settings-mutation";

const { saved, engine, handoff } = defineProps<{
  saved: FoldersDto | null;
  engine: EngineModeDto["kind"];
  handoff: boolean;
}>();

/** Folder pickers are desktop-only; the browser form is path fields. */
const canPickFolder = inShell();
const note = `Where Soulseek writes incoming transfers, where darksoulseek files finished albums, and what you share. Missing folders are created when you save. Changing Library also rewrites filed album paths to that root.${canPickFolder ? "" : " Type absolute paths on this server — folder pickers need the desktop app."}`;

const fields = [
  {
    key: "downloads",
    label: "Downloads",
    description: "Where Soulseek moves completed transfers before darksoulseek files them.",
    hint: "Must be separate from your Library folder.",
    placeholder: "/path/to/downloads",
  },
  {
    key: "incomplete",
    label: "Incomplete downloads",
    description: "Temporary folder where Soulseek writes partial files while transfers are in progress.",
    hint: "Safe to keep on fast local storage.",
    placeholder: "/path/to/incomplete",
  },
  {
    key: "library",
    label: "Library",
    description: "Where finished albums are organized, one Artist - Album folder per release.",
    hint: "If you already have albums filed, changing this rewrites their paths to the new root when you save. Move the folders on disk first.",
    placeholder: "/path/to/library",
  },
] as const satisfies readonly {
  key: Exclude<keyof FoldersDto, "shared">;
  label: string;
  description: string;
  hint: string;
  placeholder: string;
}[];

/** The form's copy: an empty shared field is "share nothing", which travels as `null`. */
const folders = ref({ downloads: "", incomplete: "", library: "", shared: "" });

watch(
  () => saved,
  (current) => {
    if (current) {
      folders.value = { ...current, shared: current.shared ?? "" };
    }
  },
  { immediate: true },
);

type Save = { folders: FoldersDto; moved: { from: string; to: string } | null };

const save = useSettingsMutation(({ folders: input }: Save) => commands.saveFolders(input), {
  saved: ({ moved }) => {
    if (moved === null) {
      notify.success("Folders saved", { key: "folders-saved" });
    } else {
      rewriteFiledPaths(moved);
    }
  },
});

const client = useQueryClient();
const saveHandoff = useSettingsMutation((on: boolean) => commands.saveLibraryHandoff(on), {
  optimistic: (settings, on) => ({ ...settings, libraryHandoff: on }),
  toast: { failed: "Could not save who manages your albums" },
  // The scan on screen lists the missing files the other way.
  saved: () => {
    client.removeQueries({ queryKey: ["library-maintenance"] });
  },
});
const handedOff = computed({
  get: () => handoff,
  set: (on: boolean) => {
    saveHandoff.mutate(on);
  },
});

const PICKER_TOAST = "folder-picker";

const choose = async (key: keyof FoldersDto, label: string) => {
  notify.dismiss(PICKER_TOAST);
  try {
    const picked = await pickFolder(`Choose the ${label.toLowerCase()} folder`);
    if (picked !== undefined) {
      folders.value[key] = picked;
    }
  } catch (error) {
    notify.failure("The folder picker did not open", error, { key: PICKER_TOAST });
  }
};

const complete = () => fields.every((field) => folders.value[field.key].trim() !== "");

const submit = () => {
  if (!complete()) {
    return;
  }
  const previousLibrary = saved?.library.trim() ?? "";
  const nextLibrary = folders.value.library.trim();
  const moved =
    previousLibrary !== "" && nextLibrary !== "" && previousLibrary !== nextLibrary
      ? { from: previousLibrary, to: nextLibrary }
      : null;
  save.mutate({ folders: { ...folders.value, shared: folders.value.shared.trim() || null }, moved });
};

const saving = computed(() => save.isPending.value || rewriting.value);

/** Where the filed paths were left, once a rewrite has failed. */
const leftBehind = computed(() => (rewriting.value ? undefined : unfinishedMoves.value[0]?.from));
</script>

<template>
  <UiSection title="Folders" :note="note">
    <form class="form" @submit.prevent="submit">
      <UiSettingsGroup>
        <UiSettingsRow
          v-for="field in fields"
          :key="field.key"
          :label="field.label"
          :description="field.description"
          :hint="field.hint"
          layout="stacked"
        >
          <div class="folder" :data-pick="canPickFolder ? 'true' : undefined">
            <UiTextField
              v-model="folders[field.key]"
              class="path"
              :label="field.label"
              hide-label
              :placeholder="field.placeholder"
            />
            <UiButton v-if="canPickFolder" size="sm" @click="choose(field.key, field.label)">
              Choose… <UiVisuallyHidden>the {{ field.label.toLowerCase() }} folder</UiVisuallyHidden>
            </UiButton>
          </div>
        </UiSettingsRow>

        <UiSettingsRow
          v-if="engine === 'external'"
          label="Shared folder"
          description="Your own slskd decides what it shares: set SLSKD_SHARED_DIR or shares.directories there, then restart it."
          layout="stacked"
        />
        <UiSettingsRow
          v-else
          label="Shared folder (optional)"
          description="Other Soulseek users can browse and download everything in it, subfolders included. Leave empty to share nothing."
          hint="Some users only let sharers download from them. Saving restarts the Soulseek engine."
          layout="stacked"
        >
          <div class="folder" :data-pick="canPickFolder ? 'true' : undefined">
            <UiTextField
              v-model="folders.shared"
              class="path"
              label="Shared folder"
              hide-label
              placeholder="Nothing is shared"
            />
            <UiButton v-if="canPickFolder" size="sm" @click="choose('shared', 'Shared')">
              Choose… <UiVisuallyHidden>the shared folder</UiVisuallyHidden>
            </UiButton>
          </div>
        </UiSettingsRow>

        <UiSettingsRow
          v-if="leftBehind"
          label="Filed paths still point at the old library"
          :description="`The new Library folder is saved, but finished albums are still listed under ${leftBehind}.`"
        >
          <UiButton size="sm" @click="rewriteFiledPaths()">Try again</UiButton>
        </UiSettingsRow>

        <UiSettingsRow
          label="Apply folder paths"
          description="Saves the folder locations, creates any missing directories, and rewrites filed paths when Library changed."
        >
          <UiButton type="submit" variant="primary" size="sm" :busy="saving" :disabled="!complete()">
            Save folders
          </UiButton>
        </UiSettingsRow>
      </UiSettingsGroup>

      <p v-if="save.message()" role="alert">{{ save.message() }}</p>
    </form>

    <UiSettingsGroup title="After an album is filed" title-id="library-handoff-title">
      <UiSettingsRow
        label="Another app manages my albums"
        description="For example, you import albums into Apple Music, then delete them from the Library folder. They still count as in your library, are not downloaded again, and their missing files are not reported."
        hint="Applies at once. If the library is on an external drive, connect it before you turn this on."
        hint-id="library-handoff-hint"
      >
        <UiSwitch
          v-model="handedOff"
          label="Another app manages my albums"
          hide-label
          aria-describedby="library-handoff-hint"
        />
      </UiSettingsRow>
    </UiSettingsGroup>
  </UiSection>
</template>

<style scoped>
.form {
  display: grid;
  gap: var(--space-lg);
}

.folder {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  align-items: center;
  gap: var(--space-md);
}

.folder[data-pick] {
  grid-template-columns: minmax(0, 1fr) auto;
}

/* Empty, it still announces, but takes no gap beside the button. */
</style>
