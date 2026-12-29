<script setup lang="ts">
import { useMutation, useQuery, useQueryClient } from "@tanstack/vue-query";
import { computed, ref } from "vue";
import { useRouter } from "vue-router";

import { listLink } from "@/app/list-memory";
import { settingsQuery } from "@/app/queries";
import { commands, inShell } from "@/shared/ipc";
import UiButton from "@/shared/ui/UiButton.vue";
import UiFaqItem from "@/shared/ui/UiFaqItem.vue";
import UiLoadError from "@/shared/ui/UiLoadError.vue";
import UiPageHeader from "@/shared/ui/UiPageHeader.vue";
import UiSettingsGroup from "@/shared/ui/UiSettingsGroup.vue";
import UiSkeleton from "@/shared/ui/UiSkeleton.vue";

import DiscogsSection from "@/shared/settings/DiscogsSection.vue";
import FoldersSection from "@/shared/settings/FoldersSection.vue";
import PreferencesSection from "@/shared/settings/PreferencesSection.vue";
import SoulseekSection from "@/shared/settings/SoulseekSection.vue";
import { useSettingsMutation } from "@/shared/settings/settings-mutation";

const router = useRouter();
const client = useQueryClient();
const settings = useQuery(settingsQuery);

const legacy = useQuery({
  queryKey: ["legacy"] as const,
  queryFn: () => commands.getLegacyStatus(),
  retry: false,
});

/** The forms are open although an old library is here: the user asked for them, or the import left something out. */
const byHand = ref(false);

const imported = useMutation({
  mutationFn: () => commands.importLegacy(),
  onSuccess: async () => {
    void client.invalidateQueries({ queryKey: ["library"] });
    // The import adopts the account and marks setup done, so the settings the shell gates on are stale now.
    await client.invalidateQueries({ queryKey: settingsQuery.queryKey });
    if (missing.value.length > 0) {
      byHand.value = true;
    }
  },
});

const errorMessage = (error: unknown): string =>
  typeof error === "object" && error !== null && "message" in error ? String(error.message) : String(error);

const importError = computed(() => (imported.error.value ? errorMessage(imported.error.value) : undefined));

/** What setup still needs, in the user's words. */
const missing = computed(() => {
  const current = settings.data.value;
  if (!current) {
    return [];
  }
  const names: string[] = [];
  if (!current.folders) {
    names.push("your folders");
  }
  if (!current.discogsConnected) {
    names.push("your Discogs account");
  }
  // A server cannot run the built-in engine, so an account saved for it does not count there.
  if (!current.soulseekReady || (!inShell() && current.engine.kind === "bundled")) {
    names.push(inShell() ? "your Soulseek account" : "your slskd");
  }
  return names;
});
const missingText = computed(() => new Intl.ListFormat("en").format(missing.value));

/** A finished install only lands here when its settings could not be read: once they can, it has no business staying. */
const retry = async () => {
  const { data } = await settings.refetch();
  if (data?.onboardingDone) {
    await router.replace(listLink("library"));
  }
};

const finish = useSettingsMutation(() => commands.finishOnboarding());

const done = () => {
  finish.mutate(undefined, {
    onSuccess: () => {
      void router.replace(listLink("library"));
    },
  });
};
</script>

<template>
  <main class="setup" tabindex="-1" aria-labelledby="setup-title" :aria-busy="settings.isPending.value">
    <UiPageHeader
      eyebrow="Welcome"
      title="Set up darksoulseek"
      title-id="setup-title"
      :description="`Three things are needed: your folders, a Discogs account and ${inShell() ? 'a Soulseek account' : 'your own slskd'}. The rest is optional, and you can change everything later in Settings.`"
    />
    <UiSkeleton v-if="settings.isPending.value || legacy.isPending.value" shape="text" :lines="6" />
    <UiLoadError v-else-if="!settings.data.value" title="Could not read the settings" @retry="retry" />
    <template v-else>
      <!--
        Today's app left a database here: the import supplies the folders, the accounts and the collection, so setup
        is one button. The forms would only ask again for what the import just wrote.
      -->
      <section v-if="legacy.data.value?.found" class="section" aria-labelledby="bring-over-title">
        <h2 id="bring-over-title">Bring your library over</h2>
        <p>
          Today's darksoulseek left {{ legacy.data.value.releases }} releases and
          {{ legacy.data.value.files }} files on this computer. Importing copies them here, reading the old
          one without writing to it, with its folders, accounts and settings. Running it again only adds what
          is new.
        </p>
        <p v-if="importError" role="alert">{{ importError }}</p>
        <div class="actions">
          <UiButton v-if="!byHand && !imported.isSuccess.value" @click="byHand = true"
            >Set up by hand</UiButton
          >
          <UiButton
            variant="primary"
            :busy="imported.isPending.value"
            :disabled="imported.isSuccess.value"
            @click="imported.mutate()"
          >
            {{ imported.isSuccess.value ? "Imported" : "Import my library" }}
          </UiButton>
        </div>
        <template v-if="imported.data.value">
          <!-- What is already here is the news when nothing new was needed: "0 releases" alone reads like a failure. -->
          <p v-if="imported.data.value.releases === 0 && imported.data.value.skipped > 0">
            Your library was already here: {{ imported.data.value.skipped }} releases, nothing new to add.
            <template v-if="imported.data.value.folders > 0 || imported.data.value.secrets.length > 0">
              Filled in {{ imported.data.value.folders }} folder paths and
              {{ imported.data.value.secrets.length }} accounts.
            </template>
          </p>
          <p v-else>
            Brought over {{ imported.data.value.releases }} releases,
            {{ imported.data.value.guessedTracks }} tracks read from file names,
            {{ imported.data.value.folders }} folder paths and
            {{ imported.data.value.secrets.length }} accounts.
          </p>
          <!-- Only what the old app could not supply is worth the user's attention. -->
          <p v-if="missing.length > 0" role="alert">
            Still needed: {{ missingText }}. Add what is missing below.
          </p>
          <template v-if="!byHand">
            <p v-if="finish.message()" role="alert">{{ finish.message() }}</p>
            <div class="actions">
              <UiButton variant="primary" :busy="finish.isPending.value" @click="done">Finish setup</UiButton>
            </div>
          </template>
        </template>
      </section>
      <!-- Nothing to import, or not everything came over: ask for the folders and accounts by hand. -->
      <template v-if="!legacy.data.value?.found || byHand">
        <FoldersSection :saved="settings.data.value.folders" :engine="settings.data.value.engine.kind" />
        <DiscogsSection
          :connected="settings.data.value.discogsConnected"
          :username="settings.data.value.discogsUsername"
        />
        <SoulseekSection :settings="settings.data.value" />
        <UiSettingsGroup>
          <UiFaqItem question="Quality and automation" tag="Optional">
            <PreferencesSection :preferences="settings.data.value.preferences" />
          </UiFaqItem>
        </UiSettingsGroup>
        <section class="section" aria-labelledby="finish-title">
          <h2 id="finish-title">Finish</h2>
          <p v-if="missing.length > 0">Still needed: {{ missingText }}.</p>
          <p v-else>Finishing starts a full sync of your Discogs collection and wantlist.</p>
          <p v-if="finish.message()" role="alert">{{ finish.message() }}</p>
          <div class="actions">
            <UiButton
              variant="primary"
              :disabled="missing.length > 0"
              :busy="finish.isPending.value"
              @click="done"
            >
              Finish setup
            </UiButton>
          </div>
        </section>
      </template>
    </template>
  </main>
</template>

<style scoped>
.setup {
  display: grid;
  align-content: start;
  outline: none;
  gap: var(--space-2xl);
  max-width: 640px;
  margin-inline: auto;
  padding: env(safe-area-inset-top) var(--space-2xl) calc(var(--space-2xl) + env(safe-area-inset-bottom));
  min-height: 100dvh;
}

.section {
  display: grid;
  gap: var(--space-md);
}

.actions {
  display: flex;
  flex-wrap: wrap;
  justify-content: flex-end;
  gap: var(--space-sm);
}
</style>
