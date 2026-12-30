<script setup lang="ts">
import { nextTick, ref, useTemplateRef, watch } from "vue";

import { commands, inShell } from "@/shared/ipc";
import { openLink } from "@/shared/open-outside";
import UiButton from "@/shared/ui/UiButton.vue";
import UiPill from "@/shared/ui/UiPill.vue";
import UiSettingsGroup from "@/shared/ui/UiSettingsGroup.vue";
import UiSettingsRow from "@/shared/ui/UiSettingsRow.vue";
import UiTextField from "@/shared/ui/UiTextField.vue";

import { secretStore } from "./secret-store";
import { useSettingsMutation } from "./settings-mutation";

defineProps<{ connected: boolean; username: string | null }>();

const TOKEN_PAGE = "https://www.discogs.com/settings/developers";

/** A plain link, so a browser can copy it or open it its own way. The desktop window has to hand it over. */
const openTokenPage = (event: MouseEvent) => {
  if (inShell()) {
    event.preventDefault();
    void openLink(TOKEN_PAGE);
  }
};

const token = ref("");
const section = useTemplateRef<HTMLElement>("section");

const connect = useSettingsMutation((value: string) => commands.connectDiscogs(value), {
  toast: { done: "Discogs connected" },
});
const disconnect = useSettingsMutation(() => commands.disconnectDiscogs(), {
  toast: { done: "Discogs disconnected", failed: "Could not disconnect Discogs" },
});

watch(token, () => {
  if (!connect.isPending.value) {
    connect.reset();
  }
});

const submit = () => {
  if (token.value.trim() === "") {
    return;
  }
  connect.mutate(token.value, {
    onSuccess: () => {
      token.value = "";
      // The form that held the focus is gone.
      void nextTick(() => section.value?.focus({ preventScroll: true }));
    },
  });
};
</script>

<template>
  <section ref="section" class="section" tabindex="-1" aria-labelledby="discogs-title">
    <header class="section-head">
      <h2 id="discogs-title">Discogs</h2>
      <p class="section-note">
        Syncs your Discogs Collection, Wantlist, and release tracklists. darksoulseek only reads from Discogs
        and never modifies your account.
      </p>
    </header>

    <UiSettingsGroup>
      <template v-if="connected">
        <UiSettingsRow
          label="Connected account"
          :description="`Connected as ${username ?? 'Discogs user'}. Disconnecting stops future Discogs syncs without deleting your local library.`"
          :hint="`Your personal access token stays ${secretStore()} and is never shown again.`"
        >
          <template #meta>
            <UiPill tone="ok">Connected</UiPill>
          </template>
          <UiButton size="sm" :busy="disconnect.isPending.value" @click="disconnect.mutate(undefined)">
            Disconnect
          </UiButton>
        </UiSettingsRow>
      </template>

      <template v-else>
        <UiSettingsRow
          label="Personal access token"
          description="On the Discogs developer page, press “Generate new token”, then paste it here."
          :hint="`Checked with Discogs right away, then kept ${secretStore()}.`"
          layout="stacked"
        >
          <form class="connect" @submit.prevent="submit">
            <UiTextField
              v-model="token"
              label="Personal access token"
              hide-label
              type="password"
              autocomplete="off"
              spellcheck="false"
              placeholder="Paste your Discogs personal access token"
              :error="connect.message()"
            />
            <div class="form-actions">
              <a class="token-link" :href="TOKEN_PAGE" target="_blank" rel="noopener" @click="openTokenPage">
                Get a token
              </a>
              <UiButton
                type="submit"
                variant="primary"
                size="sm"
                :busy="connect.isPending.value"
                :disabled="token.trim() === ''"
              >
                {{ connect.isPending.value ? "Connecting…" : "Connect" }}
              </UiButton>
            </div>
          </form>
        </UiSettingsRow>
      </template>
    </UiSettingsGroup>
  </section>
</template>

<style scoped>
.section {
  display: grid;
  gap: var(--space-lg);
  outline: none;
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

.connect {
  display: grid;
  gap: var(--space-md);
}

/* A form's action is still a row action: it sits at the trailing edge. */
.token-link {
  color: var(--color-link);
  font-size: var(--font-size-callout);
  text-decoration: underline;
}

/* A finger, not a cursor. */
@media (width < 56.25rem) {
  .token-link {
    display: inline-flex;
    align-items: center;
    min-block-size: var(--size-tap);
  }
}

.form-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: flex-end;
  gap: var(--space-sm);
}
</style>
