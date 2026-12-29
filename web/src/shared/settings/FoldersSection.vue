<script setup lang="ts">
import { computed, ref, watch } from "vue";

import {
  commands,
  errorMessage,
  type EngineModeDto,
  type FoldersDto,
  inShell,
  pickFolder,
} from "@/shared/ipc";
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

const save = useSettingsMutation((input: FoldersDto) => commands.saveFolders(input));

const pickError = ref<string>();
const rewriteLine = ref<string>();
const rewriteError = ref<string>();
const rewriting = ref(false);

const choose = async (key: keyof FoldersDto, label: string) => {
  pickError.value = undefined;
  try {
    const picked = await pickFolder(`Choose the ${label.toLowerCase()} folder`);
    if (picked !== undefined) {
      folders.value[key] = picked;
    }
  } catch (error) {
    pickError.value = `The folder picker did not open: ${errorMessage(error)}`;
  }
};

const complete = () => fields.every((field) => folders.value[field.key].trim() !== "");

const rewriteNote = (count: number): string =>
  count === 0
    ? "Library path updated. No filed paths needed rewriting."
    : `Library path updated. Rewrote ${count.toLocaleString()} filed ${count === 1 ? "path" : "paths"}.`;

const submit = () => {
  if (!complete()) {
    return;
  }
  const previousLibrary = saved?.library.trim() ?? "";
  const nextLibrary = folders.value.library.trim();
  const shouldRewrite = previousLibrary !== "" && nextLibrary !== "" && previousLibrary !== nextLibrary;
  rewriteLine.value = undefined;
  rewriteError.value = undefined;
  save.mutate(
    { ...folders.value, shared: folders.value.shared.trim() || null },
    {
      onSuccess: () => {
        if (!shouldRewrite) {
          return;
        }
        rewriting.value = true;
        void commands
          .repointLibraryRoot(previousLibrary, nextLibrary)
          .then((count) => {
            rewriteLine.value = rewriteNote(count);
          })
          .catch((error: unknown) => {
            rewriteError.value = errorMessage(error);
          })
          .finally(() => {
            rewriting.value = false;
          });
      },
    },
  );
};

const unchanged = computed(
  () =>
    saved !== null &&
    fields.every((field) => folders.value[field.key] === saved[field.key]) &&
    folders.value.shared === (saved.shared ?? ""),
);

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
          <span role="status" class="done">{{
            unchanged && !saving && !save.message() && !rewriteLine ? "Saved" : ""
          }}</span>
          <UiButton type="submit" variant="primary" size="sm" :busy="saving" :disabled="!complete()">
            Save folders
          </UiButton>
        </UiSettingsRow>
      </UiSettingsGroup>

      <p v-if="pickError" role="alert">{{ pickError }}</p>
      <p v-if="save.message()" role="alert">{{ save.message() }}</p>
      <p v-if="rewriteError" role="alert">{{ rewriteError }}</p>
      <p v-if="rewriteLine" class="status" role="status">{{ rewriteLine }}</p>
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

.done {
  color: var(--color-fg-3);
  font-size: var(--font-size-callout);
}

/* Empty, it still announces, but takes no gap beside the button. */
.done:empty {
  position: absolute;
}

.status {
  margin: 0;
  color: var(--color-ok);
  font-size: var(--font-size-callout);
}
</style>
