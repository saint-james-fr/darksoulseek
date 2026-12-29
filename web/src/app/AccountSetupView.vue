<script setup lang="ts">
/**
 * The deployed first start: the daemon created `admin`/`admin` so a browser could reach it, and this screen takes the
 * place of the app until the user chooses the name and password they will actually use. It is shown only while
 * `/auth/status` says the account is the bootstrap one; changing it writes a normal account and reloads into the app.
 */
import { ref } from "vue";

import UiButton from "@/shared/ui/UiButton.vue";
import UiTextField from "@/shared/ui/UiTextField.vue";

import { changeCredentials, endSession, failureText, MIN_PASSWORD_LENGTH, signOut } from "./auth";

const emit = defineEmits<{ done: [] }>();

const username = ref("");
const currentPassword = ref("");
const password = ref("");
const confirm = ref("");
type Field = "current" | "username" | "password" | "confirm" | "form";
const error = ref<{ field: Field; message: string }>();
const errorFor = (field: Field) => (error.value?.field === field ? error.value.message : undefined);
const refuse = (field: Field, message: string) => {
  error.value = { field, message };
};
const busy = ref(false);

const submit = async () => {
  if (busy.value) {
    return;
  }
  error.value = undefined;
  if (username.value.trim() === "") {
    refuse("username", "Pick a username.");
    return;
  }
  if (currentPassword.value === "") {
    refuse("current", "Enter the current password (admin on a fresh install).");
    return;
  }
  if (password.value.trim().length < MIN_PASSWORD_LENGTH) {
    refuse("password", `Use at least ${String(MIN_PASSWORD_LENGTH)} characters.`);
    return;
  }
  if (password.value !== confirm.value) {
    refuse("confirm", "The two passwords do not match.");
    return;
  }
  busy.value = true;
  try {
    const outcome = await changeCredentials(currentPassword.value, username.value, password.value);
    if (outcome === "ok") {
      emit("done");
      return;
    }
    if (outcome === "expired") {
      endSession();
      return;
    }
    if (outcome === "wrong") {
      refuse("current", "The current password is wrong.");
    } else {
      refuse("password", `Use at least ${String(MIN_PASSWORD_LENGTH)} characters.`);
    }
  } catch (failure) {
    refuse("form", failureText(failure));
  } finally {
    busy.value = false;
  }
};
</script>

<template>
  <main class="setup">
    <form class="card" @submit.prevent="submit">
      <h1>Set up your account</h1>
      <p class="lede">
        This server starts with <strong>admin</strong> / <strong>admin</strong> so you can reach it. Choose
        the name and password you will use from now on, with at least {{ MIN_PASSWORD_LENGTH }} characters in
        the password.
      </p>
      <UiTextField
        v-model="currentPassword"
        label="Current password"
        type="password"
        autocomplete="current-password"
        :error="errorFor('current')"
      />
      <UiTextField
        v-model="username"
        label="Your username"
        autocomplete="username"
        spellcheck="false"
        :error="errorFor('username')"
      />
      <UiTextField
        v-model="password"
        label="New password"
        type="password"
        autocomplete="new-password"
        :error="errorFor('password')"
      />
      <UiTextField
        v-model="confirm"
        label="Confirm password"
        type="password"
        autocomplete="new-password"
        :error="errorFor('confirm')"
      />
      <p v-if="errorFor('form')" role="alert">{{ errorFor("form") }}</p>
      <UiButton type="submit" variant="primary" :busy="busy">Save account</UiButton>
      <button type="button" class="signout" @click="signOut()">Sign out</button>
    </form>
  </main>
</template>

<style scoped>
.setup {
  display: grid;
  place-items: center;
  min-height: 100dvh;
  padding: calc(var(--space-xl) + env(safe-area-inset-top)) var(--space-xl)
    calc(var(--space-xl) + env(safe-area-inset-bottom));
  background: var(--color-bg);
}

.card {
  display: grid;
  gap: var(--space-lg);
  width: min(26rem, 100%);
  padding: var(--space-xl);
  border: var(--border-hairline) solid var(--color-hairline);
  border-radius: var(--radius-md);
  background: var(--color-panel);
  box-shadow: var(--shadow-sm);
}

h1 {
  margin: 0;
  font-size: var(--font-size-title-1);
  line-height: var(--line-height-title-1);
  font-weight: var(--font-weight-semibold);
}

.lede {
  margin: 0;
  color: var(--color-fg-2);
  font-size: var(--font-size-callout);
  line-height: var(--line-height-callout);
}

.signout {
  justify-self: center;
  min-height: var(--size-tap);
  padding: 0 var(--space-md);
  border: 0;
  background: transparent;
  color: var(--color-link);
  font: inherit;
  cursor: pointer;
}
</style>
