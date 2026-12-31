<script setup lang="ts">
/** The optional preferences of the setup page: the Quality settings, and the switches for the automatic stages. */
import { computed } from "vue";

import type { PreferencesDto } from "@/shared/ipc";
import UiSettingsGroup from "@/shared/ui/UiSettingsGroup.vue";
import UiSettingsRow from "@/shared/ui/UiSettingsRow.vue";
import UiSwitch from "@/shared/ui/UiSwitch.vue";

import QualitySection from "./QualitySection.vue";
import { usePreferencesMutation } from "./settings-mutation";

const { preferences } = defineProps<{ preferences: PreferencesDto }>();

const save = usePreferencesMutation();

const autoSearch = computed({
  get: () => preferences.autoSearch,
  set: (value: boolean) => {
    save.mutate({ autoSearch: value });
  },
});

const autoTransfer = computed({
  get: () => preferences.autoTransfer,
  set: (value: boolean) => {
    save.mutate({ autoTransfer: value });
  },
});
</script>

<template>
  <div class="preferences">
    <p class="note">These apply as soon as you change them, and stay editable anytime in Settings.</p>
    <QualitySection :preferences />
    <UiSettingsGroup title="Automatic stages" title-id="onboarding-auto-title">
      <UiSettingsRow
        label="Search for wanted releases automatically"
        description="Starts Soulseek hunts in the background for unhunted releases in your collection."
      >
        <UiSwitch v-model="autoSearch" label="Search for wanted releases automatically" hide-label />
      </UiSettingsRow>
      <UiSettingsRow
        label="Download the best match automatically"
        description="Queues the top verified source at or above your quality floor once found."
      >
        <UiSwitch v-model="autoTransfer" label="Download the best match automatically" hide-label />
      </UiSettingsRow>
    </UiSettingsGroup>
  </div>
</template>

<style scoped>
.preferences {
  display: grid;
  gap: var(--space-lg);
}

.note {
  max-width: 60ch;
  margin: 0;
  color: var(--color-fg-2);
  font-size: var(--font-size-callout);
  line-height: var(--line-height-callout);
}
</style>
