<script setup lang="ts">
import { useMutation, useQuery, useQueryClient } from "@tanstack/vue-query";
import { computed } from "vue";

import { appInfoQuery, releaseKeys } from "@/app/queries";
import { commands, errorMessage } from "@/shared/ipc";
import UiButton from "@/shared/ui/UiButton.vue";
import UiLoadError from "@/shared/ui/UiLoadError.vue";
import UiPill from "@/shared/ui/UiPill.vue";
import UiSettingsGroup from "@/shared/ui/UiSettingsGroup.vue";
import UiSettingsRow from "@/shared/ui/UiSettingsRow.vue";
import UiSkeleton from "@/shared/ui/UiSkeleton.vue";

import LiveActivity from "./LiveActivity.vue";

const client = useQueryClient();

const appInfo = useQuery(appInfoQuery);
const build = computed(() => appInfo.data.value?.version);

const diagnostics = useQuery({
  queryKey: ["diagnostics"] as const,
  queryFn: () => commands.getDiagnostics(),
});

const view = computed(() => diagnostics.data.value);
const failed = computed(() => (view.value?.checks ?? []).filter((check) => !check.ok));

/** The bundle is written to a file, so the page gives its path rather than a wall of text. */
const save = useMutation({ mutationFn: () => commands.writeDiagnostics() });

const saveLine = computed(() => {
  const path = save.data.value;
  return path === undefined ? undefined : `Saved to ${path}`;
});

const saveError = computed(() => {
  const failure = save.error.value;
  return failure ? errorMessage(failure) : undefined;
});

/**
 * Repairing a rollup touches derived data only, so it needs no confirmation. The releases it rewrote are announced
 * by the backend; the diagnostics read is invalidated here so the verdict updates without a reload.
 */
const repair = useMutation({
  mutationFn: () => commands.repairRollups(),
  onSuccess: () => {
    void client.invalidateQueries({ queryKey: ["diagnostics"] });
    void client.invalidateQueries({ queryKey: releaseKeys.lists() });
  },
});

/** The result names the part a user sees: recalculating can relabel rows, not only fix invisible counts. */
const repairLine = computed(() => {
  const repaired = repair.data.value;
  if (repaired === undefined) {
    return undefined;
  }
  const releases = repaired.releases.toLocaleString();
  const noun = repaired.releases === 1 ? "release" : "releases";
  return repaired.statuses === 0
    ? `Recalculated counts for ${releases} ${noun}.`
    : `Recalculated counts for ${releases} ${noun} — ${repaired.statuses.toLocaleString()} changed status.`;
});

const repairError = computed(() => {
  const failure = repair.error.value;
  return failure ? errorMessage(failure) : undefined;
});
</script>

<template>
  <section
    class="section diagnostics"
    aria-labelledby="diagnostics-title"
    :aria-busy="diagnostics.isPending.value"
  >
    <header class="section-head">
      <h2 id="diagnostics-title">Diagnostics</h2>
      <p class="section-note">
        Inspect live background activity, verify app health checks, and export a diagnostics bundle for bug
        reports.
      </p>
    </header>

    <UiSettingsGroup>
      <UiSettingsRow label="App version" description="The build this process is running.">
        <code class="version">{{ build ?? "…" }}</code>
      </UiSettingsRow>
    </UiSettingsGroup>

    <UiSkeleton v-if="diagnostics.isPending.value" shape="text" :lines="4" />
    <UiLoadError
      v-else-if="diagnostics.isError.value"
      title="Could not run the checks"
      body="Try again. If it keeps failing, restart the app, then save a diagnostics bundle below and report it."
      @retry="diagnostics.refetch()"
    />

    <template v-if="view">
      <UiSettingsGroup
        title="Checks"
        title-id="checks-title"
        description="Looks for problems in what the app has saved about your library and its background jobs."
      >
        <!-- The verdict counts the failing checks instead of hinting at them, and sits on the group it judges. -->
        <template #header>
          <UiPill :tone="failed.length === 0 ? 'ok' : 'bad'">
            {{ failed.length === 0 ? "All pass" : `${failed.length} failing` }}
          </UiPill>
        </template>
        <div class="list-wrap">
          <ul class="checks" aria-labelledby="checks-title">
            <li v-for="check in view.checks" :key="check.id" :data-ok="check.ok ? 'true' : undefined">
              <!-- Only a failing check wears a colour: a column of green pills would hide the one that matters. -->
              <UiPill :tone="check.ok ? 'neutral' : 'bad'">{{ check.ok ? "OK" : "Attention" }}</UiPill>
              <!-- A failing check says what it means and what can be done, instead of leaving the reader stuck. -->
              <div class="check-copy">
                <span class="check-name">{{ check.name }}</span>
                <p v-if="!check.ok">{{ check.detail }}</p>
                <p v-if="!check.ok">{{ check.hint }}</p>
              </div>
              <!-- The one action a failing check has, on the row it belongs to and at its trailing edge. -->
              <UiButton
                v-if="!check.ok && check.id === 'rollup'"
                variant="primary"
                size="sm"
                icon="refresh"
                :busy="repair.isPending.value"
                @click="repair.mutate()"
              >
                Recalculate counts
              </UiButton>
            </li>
          </ul>
          <p v-if="repairLine" class="status" role="status">{{ repairLine }}</p>
          <p v-if="repairError" role="alert">{{ repairError }}</p>
        </div>
      </UiSettingsGroup>
    </template>

    <UiSettingsGroup
      title="Export a report"
      title-id="bundle-title"
      description="Collects health checks, recent activity, and configuration status (without secrets) into one file you can share."
    >
      <UiSettingsRow label="Diagnostics bundle">
        <UiButton icon="download" size="sm" :busy="save.isPending.value" @click="save.mutate()">
          Save a bundle
        </UiButton>
      </UiSettingsRow>
      <UiSettingsRow v-if="saveLine || saveError" layout="stacked">
        <p v-if="saveLine" class="status" role="status">{{ saveLine }}</p>
        <p v-if="saveError" role="alert">{{ saveError }}</p>
      </UiSettingsRow>
    </UiSettingsGroup>

    <LiveActivity />
  </section>
</template>

<style scoped>
.diagnostics {
  display: grid;
  gap: var(--space-lg);
  align-content: start;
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

.version {
  padding: var(--space-2xs) var(--space-sm);
  border: var(--border-hairline) solid var(--color-hairline);
  border-radius: var(--radius-sm);
  background-color: var(--color-panel-2);
  color: var(--color-fg);
  font-size: var(--font-size-callout);
  font-variant-numeric: tabular-nums;
}

.list-wrap {
  padding: var(--space-xs) var(--space-xl);
}

.checks {
  display: grid;
  margin: 0;
  padding: 0;
  list-style: none;
}

.checks li {
  display: grid;
  grid-template-columns: 6rem minmax(0, 1fr) auto;
  align-items: start;
  gap: var(--space-md);
  padding-block: var(--space-md);
  font-size: var(--font-size-callout);
  line-height: var(--line-height-callout);
}

.checks li + li {
  border-block-start: var(--border-hairline) solid var(--color-hairline);
}

.check-copy {
  display: grid;
  gap: var(--space-2xs);
  max-width: 58ch;
  padding-block: var(--space-2xs);
}

.check-copy p {
  margin: 0;
  color: var(--color-fg-2);
}

.check-name {
  font-weight: var(--font-weight-medium);
}

.status {
  margin: 0;
  color: var(--color-fg);
  font-size: var(--font-size-callout);
  font-weight: var(--font-weight-medium);
}

/* Narrow: the repair verb gets its own finger-sized line, still on the trailing edge. */
@media (width < 56.25rem) {
  .checks li {
    grid-template-columns: 6rem minmax(0, 1fr);
  }

  .checks li > .button {
    grid-column: 1 / -1;
    justify-self: end;
  }
}
</style>
