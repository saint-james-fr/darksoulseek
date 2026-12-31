<script setup lang="ts">
/**
 * The danger zone (story 14.5): the three "stop it now" actions, each confirmed twice because none of them can be
 * undone. They are the escape hatch for a stuck hunt or a dying peer, not a way to tidy the library: nothing on disk
 * is ever deleted.
 */
import { useMutation, useQuery, useQueryClient } from "@tanstack/vue-query";
import { computed, ref } from "vue";

import { runningQuery } from "@/app/queries";
import { failureToast } from "@/shared/failure-toast";
import { commands, type StoppedDto } from "@/shared/ipc";
import { notify } from "@/shared/notify";
import UiButton from "@/shared/ui/UiButton.vue";
import UiCheckbox from "@/shared/ui/UiCheckbox.vue";
import UiPill from "@/shared/ui/UiPill.vue";
import UiLoadError from "@/shared/ui/UiLoadError.vue";
import UiSettingsGroup from "@/shared/ui/UiSettingsGroup.vue";
import UiSettingsRow from "@/shared/ui/UiSettingsRow.vue";

const client = useQueryClient();

const running = useQuery(runningQuery);

const view = computed(() => running.data.value);

/** Which button is asking "are you sure": only one at a time, so the page never has two confirmations open. */
const confirming = ref<"hunts" | "downloads" | "automation" | null>(null);
const alsoDownloads = ref(false);

const clearQuestion = (hunts: number) =>
  hunts === 0
    ? "Clear the search queue now?"
    : `Clear ${hunts.toLocaleString()} ${hunts === 1 ? "hunt" : "hunts"} now?`;

const DANGER_TOAST = "danger-zone";

/** Both halves matter: what stopped, and that it was not a delete. */
const report = ({ automationOff, hunts, transfers, failures }: StoppedDto) => {
  const parts: string[] = [];
  if (automationOff) {
    parts.push("Automatic stages are off");
  }
  if (hunts > 0) {
    parts.push(`${hunts.toLocaleString()} ${hunts === 1 ? "hunt" : "hunts"} cleared`);
  }
  if (transfers > 0) {
    parts.push(`${transfers.toLocaleString()} ${transfers === 1 ? "download" : "downloads"} stopped`);
  }
  const [first, ...others] = failures;
  if (first !== undefined) {
    const refused = `${failures.length.toLocaleString()} could not be stopped`;
    const more = others.length === 0 ? "" : ` (and ${others.length.toLocaleString()} more)`;
    notify.warning([...parts, refused].join("; "), { key: DANGER_TOAST, description: `${first}${more}` });
  } else if (parts.length === 0) {
    notify.info("Nothing was running", { key: DANGER_TOAST });
  } else {
    notify.success(parts.join("; "), {
      key: DANGER_TOAST,
      description: "Nothing in your library was deleted.",
    });
  }
};

const after = async (stopped: StoppedDto) => {
  report(stopped);
  confirming.value = null;
  alsoDownloads.value = false;
  await client.invalidateQueries();
};

const refusal = (title: string) => failureToast(() => ({ key: DANGER_TOAST, title }));

const clearHunts = useMutation({
  mutationFn: () => commands.clearSearchQueue(),
  ...refusal("Could not clear the search queue"),
  onSuccess: after,
});
const cancelDownloads = useMutation({
  mutationFn: () => commands.cancelAllDownloads(),
  ...refusal("Could not cancel the downloads"),
  onSuccess: after,
});
const stopAutomation = useMutation({
  mutationFn: () => commands.stopAllAutomation(alsoDownloads.value),
  ...refusal("Could not stop the automation"),
  onSuccess: after,
});

const busy = computed(
  () => clearHunts.isPending.value || cancelDownloads.isPending.value || stopAutomation.isPending.value,
);
</script>

<template>
  <section class="section" aria-labelledby="danger-title">
    <header class="section-head">
      <h2 id="danger-title">Danger zone</h2>
      <p class="section-note">
        Emergency controls to stop active work when something is stuck. Nothing already filed in your library
        is ever deleted, and cleared hunts keep the sources they already found.
      </p>
    </header>

    <UiLoadError
      v-if="running.isError.value && !view"
      title="Could not read what is running"
      @retry="running.refetch()"
    />
    <!-- The counts are a read that may be behind, so they never decide whether a stop is offered. -->
    <UiSettingsGroup v-if="view">
      <UiSettingsRow
        label="Clear search queue"
        description="Cancels waiting searches and returns hunting releases to not hunted."
        hint="Sources already discovered are preserved, so re-hunting later does not lose them."
      >
        <template #meta>
          <UiPill :tone="view.hunts === 0 ? 'neutral' : 'accent'">{{ view.hunts }} hunting</UiPill>
        </template>
        <template v-if="confirming !== 'hunts'">
          <UiButton variant="danger" size="sm" :disabled="busy" @click="confirming = 'hunts'">
            Clear search queue
          </UiButton>
        </template>
        <div v-else class="confirm">
          <p>{{ clearQuestion(view.hunts) }}</p>
          <UiButton variant="danger" size="sm" :busy="busy" @click="clearHunts.mutate()">Yes, clear</UiButton>
          <UiButton
            variant="plain"
            size="sm"
            class="max-shell:min-h-(--size-tap)"
            :disabled="busy"
            @click="confirming = null"
            >Back</UiButton
          >
        </div>
      </UiSettingsRow>

      <UiSettingsRow
        label="Cancel all downloads"
        description="Cancels every active transfer in Soulseek and returns those tracks to missing so they can be queued again."
        hint="Finished files already in your library are untouched."
      >
        <template #meta>
          <UiPill :tone="view.transfers === 0 ? 'neutral' : 'accent'">
            {{ view.transfers }} downloading
          </UiPill>
        </template>
        <template v-if="confirming !== 'downloads'">
          <UiButton variant="danger" size="sm" :disabled="busy" @click="confirming = 'downloads'">
            Cancel all downloads
          </UiButton>
        </template>
        <div v-else class="confirm">
          <p>Stop every active transfer?</p>
          <UiButton variant="danger" size="sm" :busy="busy" @click="cancelDownloads.mutate()">
            Yes, cancel
          </UiButton>
          <UiButton
            variant="plain"
            size="sm"
            class="max-shell:min-h-(--size-tap)"
            :disabled="busy"
            @click="confirming = null"
            >Back</UiButton
          >
        </div>
      </UiSettingsRow>

      <UiSettingsRow
        label="Stop all automation"
        description="Turns off both Auto search and Auto download and clears the search queue in one step."
        :hint="`Currently: Auto search ${view.autoSearch ? 'on' : 'off'} · Auto download ${view.autoTransfer ? 'on' : 'off'}.`"
      >
        <div v-if="confirming !== 'automation'" class="auto-stop">
          <UiCheckbox
            :model-value="alsoDownloads"
            label="Also cancel active downloads"
            :disabled="busy"
            @update:model-value="(on) => (alsoDownloads = on === true)"
          />
          <UiButton variant="danger" size="sm" :disabled="busy" @click="confirming = 'automation'">
            Stop all automation
          </UiButton>
        </div>
        <div v-else class="confirm">
          <p>
            {{
              alsoDownloads
                ? "Turn auto off, clear searches, and cancel downloads?"
                : "Turn auto off and clear searches? Downloads keep running."
            }}
          </p>
          <UiButton variant="danger" size="sm" :busy="busy" @click="stopAutomation.mutate()">
            Yes, stop
          </UiButton>
          <UiButton
            variant="plain"
            size="sm"
            class="max-shell:min-h-(--size-tap)"
            :disabled="busy"
            @click="confirming = null"
            >Back</UiButton
          >
        </div>
      </UiSettingsRow>
    </UiSettingsGroup>
  </section>
</template>

<style scoped>
.section {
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

/* A compact block in the row's action column: the option or the question first, then the verb it belongs to. */
.auto-stop,
.confirm {
  display: grid;
  justify-items: end;
  gap: var(--space-sm);
}

.confirm p {
  margin: 0;
  color: var(--color-fg);
  font-size: var(--font-size-callout);
}
</style>
