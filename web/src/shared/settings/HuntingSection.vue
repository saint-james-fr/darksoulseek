<script setup lang="ts">
/**
 * Hunting rules: how hard the app tries on its own. The switches for the two automatic stages, and the scope they
 * may touch. Separate from Quality — one is "what is good enough", this is "go ahead".
 */
import { computed } from "vue";

import type { PreferencesDto } from "@/shared/ipc";
import UiSection from "@/shared/ui/UiSection.vue";
import UiSettingsGroup from "@/shared/ui/UiSettingsGroup.vue";
import UiSettingsRow from "@/shared/ui/UiSettingsRow.vue";
import UiSwitch from "@/shared/ui/UiSwitch.vue";

import { usePreferencesMutation } from "./settings-mutation";

const { preferences } = defineProps<{ preferences: PreferencesDto }>();

const save = usePreferencesMutation();

const autoTransfer = computed({
  get: () => preferences.autoTransfer,
  set: (value: boolean) => {
    save.mutate({ autoTransfer: value });
  },
});

const includeWantlist = computed({
  get: () => preferences.autoIncludeWantlist,
  set: (value: boolean) => {
    save.mutate({ autoIncludeWantlist: value });
  },
});
</script>

<template>
  <UiSection
    title="Hunting rules"
    note="Control what the app starts on its own in the background. Hunts and downloads you trigger manually always run regardless of these switches."
  >
    <UiSettingsGroup>
      <UiSettingsRow
        label="Download the best match automatically"
        description="Queues the top verified source at or above your quality floor as soon as a hunt finds candidates."
        hint="Releases below your floor, with disagreeing sources, or with fuzzy matches still wait in Needs you."
      >
        <UiSwitch v-model="autoTransfer" label="Download the best match automatically" hide-label />
      </UiSettingsRow>

      <UiSettingsRow
        label="Always include the Discogs wantlist"
        description="Widens automatic hunting and downloading to your Discogs Wantlist in addition to your Collection."
        hint="Off by default: only your Collection is hunted on its own."
      >
        <UiSwitch v-model="includeWantlist" label="Always include the Discogs wantlist" hide-label />
      </UiSettingsRow>
    </UiSettingsGroup>
  </UiSection>
</template>
