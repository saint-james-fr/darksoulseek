import { screen, waitFor, within } from "@testing-library/vue";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";

import { autoIdle, mockApp, onboarded, renderApp, toastRegion } from "@/app/testing";
import { events, type AutoScopeDto, type ScheduleDto, type SettingsDto } from "@/shared/ipc";

/** Edits made while an earlier one is still being saved: every edit reaches the store, and stays on screen. */

afterEach(() => {
  vi.useRealTimers();
});

const everyDay: ScheduleDto = {
  startMinute: 60,
  endMinute: 480,
  days: [true, true, true, true, true, true, true],
};

/** A store whose saves wait until the test lets them land. */
const slowStore = () => {
  let schedule = everyDay;
  let settings: SettingsDto = onboarded;
  const waiting: (() => void)[] = [];
  const land = (): Promise<void> => new Promise((resolve) => waiting.push(resolve));
  const saveSchedule = vi.fn(async (args: { schedule: ScheduleDto }) => {
    await land();
    schedule = args.schedule;
    return { ...autoIdle, schedule };
  });
  const saveAutoScope = vi.fn(async (args: { scope: AutoScopeDto }) => {
    await land();
    settings = { ...settings, autoScope: args.scope };
    return settings;
  });
  const savePreferences = vi.fn(async (args: { preferences: SettingsDto["preferences"] }) => {
    await land();
    settings = { ...settings, preferences: args.preferences };
    return settings;
  });
  mockApp({
    getSettings: () => settings,
    getAuto: () => ({
      ...autoIdle,
      searchOn: settings.preferences.autoSearch,
      transferOn: settings.preferences.autoTransfer,
      schedule,
    }),
    saveSchedule,
    saveAutoScope,
    savePreferences,
  });
  return {
    saveSchedule,
    saveAutoScope,
    savePreferences,
    schedule: () => schedule,
    settings: () => settings,
    landNext: async () => {
      await waitFor(() => {
        expect(waiting.length).toBeGreaterThan(0);
      });
      waiting.shift()?.();
    },
  };
};

const day = async (name: string) =>
  within(await screen.findByRole("group", { name: "Days" })).getByRole("button", { name });

const isOn = async (name: string) => (await day(name)).getAttribute("aria-pressed") === "true";

it("keeps a day toggled while the one before is still being saved", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  const store = slowStore();
  await renderApp("/auto");
  await userEvent.click(await day("Mon"));
  await waitFor(() => {
    expect(store.saveSchedule).toHaveBeenCalledTimes(1);
  });

  await userEvent.click(await day("Tue"));
  // Longer than an edit takes to settle: two saves on the wire at once could land in either order.
  await vi.advanceTimersByTimeAsync(500);
  expect(store.saveSchedule).toHaveBeenCalledTimes(1);
  await store.landNext();
  await store.landNext();

  await waitFor(() => {
    expect(store.schedule().days).toEqual([false, false, true, true, true, true, true]);
  });
  expect(await isOn("Mon")).toBe(false);
  expect(await isOn("Tue")).toBe(false);
});

it("keeps an edit on screen when the settings change under it", async () => {
  const store = slowStore();
  await renderApp("/auto");
  await userEvent.click(await day("Mon"));
  await events.notice.emit({ kind: "settings_changed" });
  await store.landNext();

  await waitFor(() => {
    expect(store.schedule().days[0]).toBe(false);
  });
  expect(await isOn("Mon")).toBe(false);
  expect(store.saveSchedule).toHaveBeenCalledTimes(1);
});

it("puts the first value back when it is asked for while the change is being saved", async () => {
  const store = slowStore();
  await renderApp("/auto");
  await userEvent.click(await day("Mon"));
  await waitFor(() => {
    expect(store.saveSchedule).toHaveBeenCalledTimes(1);
  });

  await userEvent.click(await day("Mon"));
  await store.landNext();
  await store.landNext();

  await waitFor(() => {
    expect(store.saveSchedule).toHaveBeenCalledTimes(2);
    expect(store.schedule().days).toEqual(everyDay.days);
  });
  expect(await isOn("Mon")).toBe(true);
});

it("shows what the store says again once an edit is saved", async () => {
  let days = everyDay.days;
  mockApp({
    getAuto: () => ({ ...autoIdle, schedule: { ...everyDay, days } }),
    saveSchedule: ({ schedule }) => {
      ({ days } = schedule);
      return { ...autoIdle, schedule };
    },
  });
  await renderApp("/auto");
  await userEvent.click(await day("Mon"));
  await waitFor(() => {
    expect(days[0]).toBe(false);
  });

  // Another window turned Sunday off.
  days = [false, true, true, true, true, true, false];
  await events.notice.emit({ kind: "settings_changed" });

  await waitFor(async () => {
    expect(await isOn("Sun")).toBe(false);
  });
});

it("leaves a refused edit on screen, and sends it again with the next one", async () => {
  let refuse = true;
  const saveSchedule = vi.fn(({ schedule }: { schedule: ScheduleDto }) => {
    if (refuse) {
      throw new Error("the store is busy");
    }
    return { ...autoIdle, schedule };
  });
  mockApp({ getAuto: () => ({ ...autoIdle, schedule: everyDay }), saveSchedule });
  await renderApp("/auto");
  await userEvent.click(await day("Mon"));
  expect((await toastRegion().findByRole("alert")).textContent).toContain("the store is busy");
  expect(await isOn("Mon")).toBe(false);

  refuse = false;
  await userEvent.click(await day("Tue"));

  await waitFor(() => {
    expect(saveSchedule).toHaveBeenLastCalledWith({
      schedule: { ...everyDay, days: [false, false, true, true, true, true, true] },
    });
  });
});

it("keeps a scope filter chosen while the one before is still being saved", async () => {
  const store = slowStore();
  await renderApp("/auto");
  await userEvent.selectOptions(await screen.findByRole("combobox", { name: "First letter" }), "B");
  await waitFor(() => {
    expect(store.saveAutoScope).toHaveBeenCalledTimes(1);
  });

  await userEvent.selectOptions(screen.getByRole("combobox", { name: "Decade" }), "unknown");
  await store.landNext();
  await store.landNext();

  await waitFor(() => {
    expect(store.settings().autoScope).toMatchObject({ letter: "B", unknownDecade: true });
  });
  expect(screen.getByRole<HTMLSelectElement>("combobox", { name: "Decade" }).value).toBe("unknown");
});

it("keeps both of two quick stage switches", async () => {
  const store = slowStore();
  await renderApp("/auto");
  const before = store.settings().preferences;
  await userEvent.click(await screen.findByLabelText(/nobody has hunted/));
  await userEvent.click(screen.getByLabelText(/Download the best source/));
  expect(store.savePreferences).toHaveBeenCalledTimes(1);
  await store.landNext();
  await store.landNext();

  await waitFor(() => {
    expect(store.settings().preferences).toEqual({
      ...before,
      autoSearch: !before.autoSearch,
      autoTransfer: !before.autoTransfer,
    });
  });
});
