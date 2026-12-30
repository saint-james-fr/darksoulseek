import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { notify } from "./notify";
import { holdToasts, releaseToasts, toasts } from "./ui/toast-store";

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  vi.useRealTimers();
});

const titles = () => toasts.value.map((toast) => toast.title);

describe("lifetime", () => {
  it.each([
    ["success", 4_000],
    ["info", 5_000],
    ["warning", 8_000],
  ] as const)("a %s leaves by itself after %d ms", (tone, lasts) => {
    notify[tone]("Said");
    expect(toasts.value[0]).toMatchObject({ tone, title: "Said" });

    vi.advanceTimersByTime(lasts - 1);
    expect(titles()).toEqual(["Said"]);
    vi.advanceTimersByTime(1);
    expect(titles()).toEqual([]);
  });

  it("an error stays until it is dismissed", () => {
    notify.error("Could not stop", { key: "stop" });
    vi.advanceTimersByTime(60 * 60_000);
    expect(titles()).toEqual(["Could not stop"]);

    notify.dismiss("stop");
    expect(titles()).toEqual([]);
  });

  it("takes a duration of its own, and persistent keeps any tone", () => {
    notify.success("Brief", { duration: 1_000 });
    notify.warning("The log could not be written", { duration: "persistent" });
    vi.advanceTimersByTime(1_000);
    expect(titles()).toEqual(["The log could not be written"]);
    vi.advanceTimersByTime(60_000);
    expect(titles()).toEqual(["The log could not be written"]);
  });

  it("gives an action at least ten seconds, and does not cut a longer or persistent toast short", () => {
    const action = { label: "Open", run: () => undefined };
    notify.success("Started", { action });
    notify.warning("Slow", { action, duration: 12_000 });
    notify.error("Refused", { action });

    vi.advanceTimersByTime(9_999);
    expect(titles()).toEqual(["Started", "Slow", "Refused"]);
    vi.advanceTimersByTime(1);
    expect(titles()).toEqual(["Slow", "Refused"]);
    vi.advanceTimersByTime(2_000);
    expect(titles()).toEqual(["Refused"]);
  });
});

describe("holding the countdown", () => {
  it("continues from where it stopped, once every reason to hold is over", () => {
    notify.success("Said");
    vi.advanceTimersByTime(3_000);

    holdToasts("hover");
    holdToasts("focus");
    vi.advanceTimersByTime(60_000);
    releaseToasts("hover");
    vi.advanceTimersByTime(60_000);
    expect(titles()).toEqual(["Said"]);

    releaseToasts("focus");
    vi.advanceTimersByTime(999);
    expect(titles()).toEqual(["Said"]);
    vi.advanceTimersByTime(1);
    expect(titles()).toEqual([]);
  });

  it("holds a toast that arrives meanwhile, for its whole life", () => {
    holdToasts("hidden");
    notify.success("Said");
    vi.advanceTimersByTime(60_000);
    releaseToasts("hidden");
    vi.advanceTimersByTime(3_999);
    expect(titles()).toEqual(["Said"]);
    vi.advanceTimersByTime(1);
    expect(titles()).toEqual([]);
  });
});

describe("the stack", () => {
  it("replaces a toast with the same key where it stands and starts its time again", () => {
    notify.success("3 hunts stopped", { key: "stop" });
    notify.info("Other");
    const [first] = toasts.value;
    vi.advanceTimersByTime(3_000);

    notify.success("4 hunts stopped", { key: "stop" });
    expect(titles()).toEqual(["4 hunts stopped", "Other"]);
    expect(toasts.value[0]?.id).toBe(first?.id);

    vi.advanceTimersByTime(3_999);
    expect(titles()).toContain("4 hunts stopped");
    vi.advanceTimersByTime(1);
    expect(titles()).toEqual([]);
  });

  it("drops the old countdown when an error takes the place of a timed toast", () => {
    notify.success("Saved", { key: "save" });
    notify.error("Could not save", { key: "save" });
    vi.advanceTimersByTime(60_000);
    expect(titles()).toEqual(["Could not save"]);
  });

  it("does not stack the same message, but keeps different ones apart", () => {
    notify.error("Could not hunt", { description: "offline" });
    notify.error("Could not hunt", { description: "offline" });
    expect(titles()).toHaveLength(1);
    notify.error("Could not hunt", { description: "no tracklist" });
    expect(titles()).toHaveLength(2);
  });

  it("shows three at most: the oldest timed one makes room before an older error does", () => {
    notify.error("Error 1");
    notify.success("Success 1");
    notify.success("Success 2");
    notify.success("Success 3");
    expect(titles()).toEqual(["Error 1", "Success 2", "Success 3"]);
  });

  it("drops the oldest when nothing would leave by itself", () => {
    for (const title of ["Error 1", "Error 2", "Error 3", "Error 4"]) {
      notify.error(title);
    }
    expect(titles()).toEqual(["Error 2", "Error 3", "Error 4"]);
  });
});

it("a failure says what did not happen and quotes the backend", () => {
  notify.failure("Could not hunt Broadcast", { message: "no tracklist" }, { key: "hunt:1" });
  expect(toasts.value[0]).toMatchObject({
    key: "hunt:1",
    tone: "error",
    title: "Could not hunt Broadcast",
    description: "no tracklist",
  });
});

describe("promise", () => {
  /** A promise the test settles when it wants to. */
  const deferred = <T>() => {
    let resolve: (value: T) => void = () => undefined;
    let reject: (error: Error) => void = () => undefined;
    const promise = new Promise<T>((yes, no) => {
      resolve = yes;
      reject = no;
    });
    return { promise, resolve, reject };
  };

  it("says the work is running for as long as it runs, then how it went", async () => {
    const work = deferred<number>();
    notify.promise(work.promise, {
      pending: "Rewriting paths…",
      success: (count) => ({ title: "Folders saved", description: `${String(count)} paths` }),
      error: "Could not rewrite the paths",
    });
    vi.advanceTimersByTime(60_000);
    expect(toasts.value[0]).toMatchObject({ tone: "info", title: "Rewriting paths…", pending: true });

    work.resolve(12);
    await vi.advanceTimersByTimeAsync(0);
    expect(toasts.value).toHaveLength(1);
    expect(toasts.value[0]).toMatchObject({
      tone: "success",
      title: "Folders saved",
      description: "12 paths",
    });
    expect(toasts.value[0]?.pending).toBeUndefined();
    vi.advanceTimersByTime(4_000);
    expect(titles()).toEqual([]);
  });

  it("ends in a persistent error with the reason", async () => {
    const work = deferred<number>();
    notify.promise(work.promise, { pending: "Saving…", success: "Saved", error: "Could not save" });
    work.reject(new Error("disk full"));
    await vi.advanceTimersByTimeAsync(60_000);
    expect(toasts.value[0]).toMatchObject({
      tone: "error",
      title: "Could not save",
      description: "disk full",
    });
  });
});
