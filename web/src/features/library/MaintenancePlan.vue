<script setup lang="ts">
import { computed } from "vue";

import { inShell } from "@/shared/ipc";
import UiButton from "@/shared/ui/UiButton.vue";
import UiCheckbox from "@/shared/ui/UiCheckbox.vue";
import UiProgress from "@/shared/ui/UiProgress.vue";
import UiSettingsGroup from "@/shared/ui/UiSettingsGroup.vue";
import UiSettingsRow from "@/shared/ui/UiSettingsRow.vue";

import MaintenanceRowDone from "./MaintenanceRowDone.vue";
import { deletePlanLine, pathFileName, retagPlanLine } from "./maintenance-display";
import type { MaintenancePageContext } from "./use-maintenance-page";

const { page } = defineProps<{ page: MaintenancePageContext }>();

const plan = computed(() => page.plan);

const choices = computed(() => {
  const { tagChanges, deletions, staleClears } = page.plan.left.value;
  return [
    { part: "retag" as const, label: "Retag files", description: retagPlanLine(tagChanges) },
    { part: "deleteCopies" as const, label: "Delete listed copies", description: deletePlanLine(deletions) },
    {
      part: "clearStaleRefs" as const,
      label: "Clear broken references",
      description:
        staleClears > 0
          ? `Missing or unreadable files in this report: ${String(staleClears)}`
          : "No broken files in this report.",
      nothing: staleClears === 0,
    },
  ];
});

const LINK =
  "report-link cursor-pointer border-0 bg-transparent p-0 text-callout text-link underline [font:inherit]";
</script>

<template>
  <div class="lane-head mb-sm grid min-h-[3.25rem] gap-2xs">
    <h2 id="plan-title">Bulk plan</h2>
    <p class="note m-0 text-callout text-fg-2">
      Bulk changes come from the report of your last library scan. They retag or delete only what that report
      lists; rescue, dupes, and orphans stay on their own tabs. Apply updates the library and this session’s
      counts — the report stays as it was until you <strong>Scan again</strong>.
    </p>
  </div>
  <UiSettingsGroup>
    <UiSettingsRow
      v-for="{ part, label, description, nothing } in choices"
      :key="part"
      :label="label"
      :description="description"
    >
      <UiCheckbox
        :label="label"
        hide-label
        :model-value="plan.options[part]"
        :disabled="page.running.value || plan.inFlight.value || nothing === true"
        @update:model-value="(on) => plan.choose(part, on === true)"
      />
    </UiSettingsRow>
    <UiSettingsRow :label="plan.label.value" description="Runs only the checkboxes you left on.">
      <MaintenanceRowDone :done="plan.settled.value">
        <UiButton
          v-if="!plan.inFlight.value"
          size="sm"
          variant="danger"
          :disabled="!plan.canApply.value"
          @click="void plan.start()"
        >
          Apply selected
        </UiButton>
        <UiButton v-else size="sm" :busy="plan.stopping.value" @click="plan.stop()">Stop apply</UiButton>
      </MaintenanceRowDone>
    </UiSettingsRow>
  </UiSettingsGroup>
  <div
    v-if="plan.inFlight.value || plan.progress.value !== null"
    class="apply-progress"
    role="status"
    aria-live="polite"
  >
    <UiProgress
      :label="plan.progressLabel.value"
      :detail="plan.progressDetail.value"
      :value="plan.progress.value?.done"
      :max="plan.progress.value?.total"
    />
  </div>
  <p v-if="page.scanResult.value?.jsonPath" class="note m-0 text-callout text-fg-2">
    Saved scan (same data Apply uses):
    <button type="button" :class="LINK" @click="void page.openMaintenanceReport('json')">
      {{ pathFileName(page.scanResult.value.jsonPath) }}
    </button>
    · Human summary:
    <button type="button" :class="LINK" @click="void page.openMaintenanceReport('md')">
      {{ inShell() ? "Save a copy" : "Open" }}
    </button>
  </p>
</template>

<style scoped>
.apply-progress {
  display: grid;
  gap: var(--space-sm);
  width: 100%;
}

.apply-progress :deep(.progress),
.apply-progress :deep(.rail) {
  width: 100%;
}
</style>
