<script setup lang="ts">
import { computed, ref, watch } from "vue";

import { commands, type EngineModeDto, type FoldersDto, inShell, pickFolder } from "@/shared/ipc";
import { notify } from "@/shared/notify";
import UiButton from "@/shared/ui/UiButton.vue";
import UiSettingsGroup from "@/shared/ui/UiSettingsGroup.vue";
import UiSettingsRow from "@/shared/ui/UiSettingsRow.vue";
import UiTextField from "@/shared/ui/UiTextField.vue";
import UiVisuallyHidden from "@/shared/ui/UiVisuallyHidden.vue";

import { useSettingsMutation } from "./settings-mutation";

const { saved, engine } = defineProps<{ saved: FoldersDto | null; engine: EngineModeDto["kind"] }>();

/** Folder pickers are desktop-only; the browser form is path fields. */
const canPickFolder = inShell();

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

/** Kept apart from a plain save, which must not replace the toast that offers to try the rewrite again. */
const REWRITE_TOAST = "folders-rewrite";
const rewriting = ref(false);

const rewriteNote = (count: number): string =>
  count === 0
    ? "No filed paths needed rewriting."
    : `Rewrote ${count.toLocaleString()} filed ${count === 1 ? "path" : "paths"} to the new library folder.`;

/**
 * Points the filed paths at the new library folder. The folder is already saved by now, so saving again would find
 * nothing to change: the toast is the way to try this half again.
 */
const rewritePaths = (from: string, to: string) => {
  rewriting.value = true;
  const work = commands.repointLibraryRoot(from, to).finally(() => {
    rewriting.value = false;
  });
  notify.promise(
    work,
    {
      pending: "Rewriting filed paths",
      success: (count) => ({ title: "Folders saved", description: rewriteNote(count) }),
      error: {
        title: "Folders saved, but filed paths still point at the old library",
        action: {
          label: "Try again",
          run: () => {
            rewritePaths(from, to);
          },
        },
      },
    },
    { key: REWRITE_TOAST },
  );
};

type Save = { folders: FoldersDto; moved: { from: string; to: string } | null };

const save = useSettingsMutation(({ folders: input }: Save) => commands.saveFolders(input), {
  saved: ({ moved }) => {
    if (moved === null) {
      notify.success("Folders saved", { key: "folders-saved" });
    } else {
      rewritePaths(moved.from, moved.to);
    }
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
</script>

<template>
  <section class="section" aria-labelledby="folders-title">
    <header class="section-head">
      <h2 id="folders-title">Folders</h2>
      <p class="section-note">
        Where Soulseek writes incoming transfers, where darksoulseek files finished albums, and what you
        share. Missing folders are created when you save. Changing Library also rewrites filed album paths to
        that root.
        <template v-if="!canPickFolder">
          Type absolute paths on this server — folder pickers need the desktop app.</template
        >
      </p>
    </header>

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
  </section>
</template>

<style scoped>
.section,
.form {
  display: grid;
  gap: var(--space-lg);
}

.section-head {
  display: grid;
  gap: var(--space-2xs);
}

.section-head h2 {
  margin: 0;
  color: var(--color-fg);
  font-size: var(--font-size-title-2);
  font-weight: var(--font-weight-semibold);
  line-height: var(--line-height-title-2);
}

.section-note {
  max-width: 60ch;
  margin: 0;
  color: var(--color-fg-2);
  font-size: var(--font-size-callout);
  line-height: var(--line-height-callout);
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
