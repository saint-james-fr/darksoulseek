import { useMutation, useQueryClient } from "@tanstack/vue-query";

import { settingsQuery } from "@/app/queries";
import { commands, errorMessage, type PreferencesDto, type SettingsDto } from "@/shared/ipc";
import { notify } from "@/shared/notify";

const settingsMutationKey = ["settings"] as const;

/**
 * A settings command: every one answers with the new settings, which replace the cached ones.
 *
 * Settings commands run one at a time (one mutation scope), and `send` gets the cached settings as they are when
 * its turn comes, so a command can fill in fields from the latest state rather than from a stale prop. With
 * `optimistic`, the cache shows the change at once; a failure refetches the stored settings. A reply only
 * replaces the cache when no other settings command is waiting, so an older reply never undoes a newer change.
 *
 * `toast` names the outcomes worth a toast: `failed` where no field can carry the reason, `done` where the change is
 * not visible by itself (`detail` is its second line). A form that shows the refusal on its field reads `message()` instead.
 */
export const useSettingsMutation = <Input>(
  send: (input: Input, cached: SettingsDto | undefined) => Promise<SettingsDto>,
  options: {
    optimistic?: (settings: SettingsDto, input: Input) => SettingsDto;
    toast?: { failed?: string; done?: string; detail?: string };
    /** Work that follows a save. Unlike a `mutate` callback, it still runs once the page is gone. */
    saved?: (input: Input) => void;
  } = {},
) => {
  const { optimistic, toast } = options;
  /** One place per setting: trying again takes the last refusal away, and an outcome replaces the one before. */
  const key = `settings:${toast?.failed ?? toast?.done ?? ""}`;
  const client = useQueryClient();
  const mutation = useMutation({
    mutationKey: settingsMutationKey,
    scope: { id: "settings" },
    mutationFn: (input: Input) => send(input, client.getQueryData(settingsQuery.queryKey)),
    onMutate: async (input) => {
      if (toast) {
        notify.dismiss(key);
      }
      if (optimistic) {
        await client.cancelQueries({ queryKey: settingsQuery.queryKey });
        client.setQueryData(settingsQuery.queryKey, (settings) => settings && optimistic(settings, input));
      }
    },
    onSuccess: (settings, input) => {
      // This mutation still counts as pending while its onSuccess runs.
      if (client.isMutating({ mutationKey: settingsMutationKey }) <= 1) {
        client.setQueryData(settingsQuery.queryKey, settings);
      }
      if (toast?.done !== undefined) {
        notify.success(toast.done, { key, description: toast.detail });
      }
      options.saved?.(input);
    },
    onError: (error) => {
      if (toast?.failed !== undefined) {
        notify.failure(toast.failed, error, { key });
      }
      return client.invalidateQueries({ queryKey: settingsQuery.queryKey });
    },
  });
  return {
    ...mutation,
    message: () => (mutation.error.value ? errorMessage(mutation.error.value) : undefined),
  };
};

/**
 * Saves the preferences that changed. The command takes all of them, so the rest come from the cached settings when
 * its turn comes: two quick changes both land, instead of the second putting the first one back.
 */
export const usePreferencesMutation = ({ failed = "Could not save the preference", saved = () => {} } = {}) =>
  useSettingsMutation(
    (patch: Partial<PreferencesDto>, cached) =>
      cached === undefined
        ? Promise.reject(new Error("settings are not loaded yet"))
        : commands.savePreferences({ ...cached.preferences, ...patch }),
    {
      optimistic: (settings, patch) => ({ ...settings, preferences: { ...settings.preferences, ...patch } }),
      toast: { failed },
      saved,
    },
  );
