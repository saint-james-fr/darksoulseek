<script setup lang="ts">
/**
 * Daemon sign-in account (browser builds only). Changing it ends every session; the next sign-in uses the new
 * credentials. Username is prefilled so changing only the password is one form.
 */
import { useQuery, useQueryClient } from "@tanstack/vue-query";
import { computed, ref, watch } from "vue";

import { authStatus, changeCredentials, endSession, failureText, MIN_PASSWORD_LENGTH } from "@/app/auth";
import { notify } from "@/shared/notify";
import UiButton from "@/shared/ui/UiButton.vue";
import UiSettingsGroup from "@/shared/ui/UiSettingsGroup.vue";
import UiSettingsRow from "@/shared/ui/UiSettingsRow.vue";
import UiTextField from "@/shared/ui/UiTextField.vue";

const client = useQueryClient();
const status = useQuery({
  queryKey: ["auth-status"] as const,
  queryFn: authStatus,
});

const username = ref("");
const currentPassword = ref("");
const password = ref("");
const confirm = ref("");
const error = ref<string>();
/** A wrong current password is said on its own field: the rest of the form is fine. */
const passwordError = ref<string>();
const busy = ref(false);

watch(
  () => status.data.value?.username,
  (value) => {
    if (value !== null && value !== undefined && username.value === "") {
      username.value = value;
    }
  },
  { immediate: true },
);

watch(currentPassword, () => {
  passwordError.value = undefined;
});

const accountId = computed(() => status.data.value?.username ?? "—");

const canSave = computed(
  () =>
    username.value.trim() !== "" &&
    currentPassword.value !== "" &&
    password.value.trim().length >= MIN_PASSWORD_LENGTH &&
    password.value === confirm.value,
);

const save = async () => {
  if (busy.value || !canSave.value) {
    return;
  }
  error.value = undefined;
  passwordError.value = undefined;
  busy.value = true;
  try {
    const outcome = await changeCredentials(currentPassword.value, username.value, password.value);
    if (outcome === "ok") {
      currentPassword.value = "";
      password.value = "";
      confirm.value = "";
      notify.success("Account saved", {
        key: "profile-saved",
        description: "Use the new credentials the next time you sign in.",
      });
      await client.invalidateQueries({ queryKey: ["auth-status"] });
      return;
    }
    if (outcome === "expired") {
      endSession();
      return;
    }
    if (outcome === "wrong") {
      passwordError.value = "The current password is wrong.";
      return;
    }
    error.value = `Pick a username, and a password of at least ${String(MIN_PASSWORD_LENGTH)} characters.`;
  } catch (failure) {
    error.value = failureText(failure);
  } finally {
    busy.value = false;
  }
};
</script>

<template>
  <section class="section" aria-labelledby="profile-title">
    <header class="section-head">
      <h2 id="profile-title">Profile</h2>
      <p class="section-note">
        The one account used to sign in to this server. Changing it signs out every other browser.
      </p>
    </header>

    <UiSettingsGroup>
      <UiSettingsRow label="Signed in as" description="The name you type on the sign-in page.">
        <code class="account-id">{{ accountId }}</code>
      </UiSettingsRow>

      <UiSettingsRow
        label="Username and password"
        description="Choose a new username or password. Your current password is required, and the new one needs at least 8 characters."
        layout="stacked"
      >
        <form class="form" @submit.prevent="save">
          <UiTextField v-model="username" label="Username" autocomplete="username" spellcheck="false" />
          <UiTextField
            v-model="currentPassword"
            label="Current password"
            type="password"
            autocomplete="current-password"
            :error="passwordError"
          />
          <UiTextField v-model="password" label="New password" type="password" autocomplete="new-password" />
          <UiTextField
            v-model="confirm"
            label="Confirm password"
            type="password"
            autocomplete="new-password"
          />
          <p v-if="error" role="alert">{{ error }}</p>
          <div class="form-actions">
            <UiButton type="submit" variant="primary" size="sm" :busy="busy" :disabled="!canSave">
              Save account
            </UiButton>
          </div>
        </form>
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

.account-id {
  padding: var(--space-2xs) var(--space-sm);
  border: var(--border-hairline) solid var(--color-hairline);
  border-radius: var(--radius-sm);
  background-color: var(--color-panel-2);
  color: var(--color-fg);
  font-size: var(--font-size-callout);
  font-variant-numeric: tabular-nums;
}

.form {
  display: grid;
  gap: var(--space-md);
  max-width: 26rem;
}

.form-actions {
  display: flex;
  justify-content: flex-end;
}
</style>
