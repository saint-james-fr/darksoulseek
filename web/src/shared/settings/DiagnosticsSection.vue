<script setup lang="ts">
import { useMutation, useQuery, useQueryClient } from "@tanstack/vue-query";
import { computed } from "vue";

import { appInfoQuery, releaseKeys } from "@/app/queries";
import { failureToast } from "@/shared/failure-toast";
import { commands } from "@/shared/ipc";
import { notify } from "@/shared/notify";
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
  // No notice says when this changes, so opening the page always asks again.
  refetchOnMount: "always",
});

const view = computed(() => diagnostics.data.value);
const failed = computed(() => (view.value?.checks ?? []).filter((check) => !check.ok));

/** The bundle is written to a file, so the page gives its path rather than a wall of text. */
const save = useMutation({
  mutationFn: () => {
    const written = commands.writeDiagnostics();
    notify.promise(written, {
      pending: "Saving a diagnostics bundle",
      success: (path) => ({ title: "Diagnostics bundle saved", description: path }),
      error: "Could not save the diagnostics bundle",
    });
    return written;
  },
});

/**
 * Repairing a rollup touches derived data only, so it needs no confirmation. The releases it rewrote are announced
 * by the backend; the diagnostics read is invalidated here so the verdict updates without a reload.
 */
const repair = useMutation({
  mutationFn: () => commands.repairRollups(),
  ...failureToast(() => ({ key: "rollup-repair", title: "Could not recalculate the counts" })),
  onSuccess: ({ releases, statuses }) => {
    // Recalculating can relabel rows, not only fix counts nobody sees, so the second line says how many.
    notify.success(
      `Recalculated counts for ${releases.toLocaleString()} ${releases === 1 ? "release" : "releases"}`,
      {
        key: "rollup-repair",
        description:
          statuses === 0
            ? undefined
            : `${statuses.toLocaleString()} ${statuses === 1 ? "release" : "releases"} changed status.`,
      },
    );
    void client.invalidateQueries({ queryKey: ["diagnostics"] });
    void client.invalidateQueries({ queryKey: releaseKeys.lists() });
  },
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
