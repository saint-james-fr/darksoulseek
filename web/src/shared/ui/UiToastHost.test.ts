import { fireEvent, render, screen, within } from "@testing-library/vue";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { nextTick } from "vue";

import { notify } from "@/shared/notify";

import { toasts } from "./toast-store";
import UiToastHost from "./UiToastHost.vue";

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

const region = () => screen.getByRole("region", { name: "Notifications" });

/** The host beside a page with something to focus, and the drawer's kind of listener on the window. */
const mount = () => {
  const outside = vi.fn();
  render({
    components: { UiToastHost },
    template: `<main tabindex="-1"><button>Page button</button></main><UiToastHost />`,
  });
  const onKey = (event: KeyboardEvent) => {
    if (event.key === "Escape") {
      outside();
    }
  };
  window.addEventListener("keydown", onKey, { once: true });
  return { outside, button: screen.getByRole("button", { name: "Page button" }) };
};

describe("announcements", () => {
  it("is one region, always there, that mounts no empty alert or status", () => {
    mount();
    expect(region().querySelector("[aria-live='polite']")).not.toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.queryByRole("status")).toBeNull();
  });

  it.each(["success", "info", "warning"] as const)("adds a %s to the polite list", async (tone) => {
    mount();
    notify[tone]("3 hunts stopped", { description: "Broadcast" });
    const card = await within(region()).findByRole("group", { name: "3 hunts stopped" });
    expect(card.dataset.tone).toBe(tone);
    expect(card.closest("[aria-live]")?.getAttribute("aria-live")).toBe("polite");
    expect(within(card).getByText("Broadcast")).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("makes an error an alert, and keeps the polite list from saying it again", async () => {
    mount();
    notify.error("Could not stop");
    const card = await screen.findByRole("alert");
    expect(card.textContent).toContain("Could not stop");
    expect(card.parentElement?.closest("[aria-live]")?.getAttribute("aria-live")).toBe("off");
  });

  it("puts a new message in a new element, so the same place is announced again", async () => {
    mount();
    notify.error("Could not stop", { key: "stop" });
    const first = await screen.findByRole("alert");
    notify.error("Could not stop", { key: "stop" });
    await nextTick();
    expect(screen.getAllByRole("alert")).toHaveLength(1);
    expect(screen.getByRole("alert")).not.toBe(first);
  });
});

describe("the pointer", () => {
  it("dismisses with the x and leaves the others", async () => {
    mount();
    notify.error("First");
    notify.error("Second");
    const [first] = await screen.findAllByRole("alert");
    await userEvent.click(within(first as HTMLElement).getByRole("button", { name: "Dismiss" }));
    expect(screen.getByRole("alert").textContent).toContain("Second");
  });

  it("runs the action once and dismisses", async () => {
    mount();
    const run = vi.fn();
    notify.error("Could not rewrite the paths", { action: { label: "Try again", run } });
    await userEvent.click(await screen.findByRole("button", { name: "Try again" }));
    expect(run).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("holds the countdown while it is over a toast", async () => {
    vi.useFakeTimers();
    mount();
    notify.success("Saved");
    await nextTick();
    await fireEvent.pointerEnter(region());
    vi.advanceTimersByTime(60_000);
    expect(toasts.value).toHaveLength(1);
    await fireEvent.pointerLeave(region());
    vi.advanceTimersByTime(4_000);
    expect(toasts.value).toHaveLength(0);
  });
});

it("holds the countdown while the window is hidden", () => {
  vi.useFakeTimers();
  mount();
  const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
  document.dispatchEvent(new Event("visibilitychange"));
  notify.success("Saved");
  vi.advanceTimersByTime(60_000);
  expect(toasts.value).toHaveLength(1);
  hidden.mockReturnValue(false);
  document.dispatchEvent(new Event("visibilitychange"));
  vi.advanceTimersByTime(4_000);
  expect(toasts.value).toHaveLength(0);
});

describe("the keyboard", () => {
  it("never takes the focus by itself", async () => {
    const { button } = mount();
    button.focus();
    notify.error("Could not stop");
    await screen.findByRole("alert");
    expect(document.activeElement).toBe(button);
  });

  it("goes to the newest toast on F8 and holds it there; Escape dismisses it and gives the focus back", async () => {
    vi.useFakeTimers();
    const { outside, button } = mount();
    button.focus();
    notify.error("Older");
    notify.success("Newest");
    await nextTick();

    await fireEvent.keyDown(window, { key: "F8" });
    const newest = within(region()).getByRole("group", { name: "Newest" });
    expect(document.activeElement).toBe(newest);
    vi.advanceTimersByTime(60_000);
    expect(toasts.value).toHaveLength(2);

    await fireEvent.keyDown(newest, { key: "Escape" });
    expect(toasts.value.map((toast) => toast.title)).toEqual(["Older"]);
    expect(document.activeElement).toBe(button);
    // A drawer or a palette open behind the toast did not hear that Escape.
    expect(outside).not.toHaveBeenCalled();
  });

  it("leaves Escape alone when the focus is elsewhere", async () => {
    const { outside, button } = mount();
    button.focus();
    notify.error("Could not stop");
    await screen.findByRole("alert");
    await userEvent.keyboard("{Escape}");
    expect(outside).toHaveBeenCalledTimes(1);
    expect(screen.getByRole("alert")).toBeTruthy();
  });

  it("does nothing on F8 when there is no toast", async () => {
    const { button } = mount();
    button.focus();
    await fireEvent.keyDown(window, { key: "F8" });
    expect(document.activeElement).toBe(button);
  });

  it("returns the focus after the x, and to the page when what had it is gone", async () => {
    const { button } = mount();
    button.focus();
    notify.error("Could not stop", { key: "stop" });
    await screen.findByRole("alert");
    await fireEvent.keyDown(window, { key: "F8" });
    await userEvent.tab();
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Dismiss" }));
    await userEvent.keyboard("{Enter}");
    expect(document.activeElement).toBe(button);

    notify.error("Could not stop", { key: "stop" });
    await screen.findByRole("alert");
    await fireEvent.keyDown(window, { key: "F8" });
    button.remove();
    await userEvent.keyboard("{Escape}");
    expect(document.activeElement).toBe(screen.getByRole("main"));
  });

  it("returns the focus when the focused toast is taken away by a retry", async () => {
    const { button } = mount();
    button.focus();
    notify.error("Could not stop", { key: "stop" });
    await screen.findByRole("alert");
    await fireEvent.keyDown(window, { key: "F8" });
    notify.dismiss("stop");
    await nextTick();
    expect(document.activeElement).toBe(button);
  });
});

describe("a long description", () => {
  it("can be scrolled from the keyboard, and only then takes a tab stop", async () => {
    mount();
    notify.error("Short", { description: "One line" });
    expect((await screen.findByText("One line")).hasAttribute("tabindex")).toBe(false);

    vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockReturnValue(400);
    notify.error("Long", { description: "Many lines" });
    const details = await screen.findByText("Many lines");
    await nextTick();
    expect(details.getAttribute("tabindex")).toBe("0");
  });
});
