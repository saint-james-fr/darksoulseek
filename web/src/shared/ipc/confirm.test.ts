import { afterEach, expect, it, vi } from "vitest";

import { confirmAction } from "./confirm";
import { mockCommands } from "./testing";

type Internals = { __TAURI_INTERNALS__?: { invoke: (command: string, args: unknown) => Promise<unknown> } };

/** The desktop window, with the dialog plugin answering as `reply` does. */
const shell = (reply: () => Promise<unknown>) => {
  mockCommands();
  const invoke = vi.fn<(command: string, args: unknown) => Promise<unknown>>(() => reply());
  const internals = (window as unknown as Internals).__TAURI_INTERNALS__;
  if (internals) {
    internals.invoke = invoke;
  }
  return invoke;
};

afterEach(() => {
  vi.restoreAllMocks();
});

it("asks through the system dialog in the desktop app, and waits for the answer", async () => {
  const native = vi.spyOn(window, "confirm");
  const invoke = shell(() => Promise.resolve("Ok"));

  await expect(confirmAction("Delete 3 files?")).resolves.toBe(true);

  expect(invoke.mock.calls[0]?.[0]).toBe("plugin:dialog|message");
  expect(invoke.mock.calls[0]?.[1]).toMatchObject({ message: "Delete 3 files?", buttons: "OkCancel" });
  expect(native).not.toHaveBeenCalled();
});

it("takes a cancelled or a failed dialog as a no", async () => {
  shell(() => Promise.resolve("Cancel"));
  await expect(confirmAction("Delete?")).resolves.toBe(false);

  const said = vi.spyOn(console, "error").mockReturnValue(undefined);
  shell(() => Promise.reject(new Error("dialog.message not allowed")));
  await expect(confirmAction("Delete?")).resolves.toBe(false);
  expect(said).toHaveBeenCalled();
});

it("shows one question at a time, and can ask again once it is answered", async () => {
  let reply: (value: string) => void = () => undefined;
  const invoke = shell(
    () =>
      new Promise((resolve) => {
        reply = resolve;
      }),
  );

  const first = confirmAction("Delete?");
  await expect(confirmAction("Delete?")).resolves.toBe(false);
  expect(invoke).toHaveBeenCalledTimes(1);
  reply("Ok");
  await expect(first).resolves.toBe(true);

  const again = confirmAction("Delete?");
  expect(invoke).toHaveBeenCalledTimes(2);
  reply("Ok");
  await expect(again).resolves.toBe(true);
});

it("uses the browser's own dialog in a browser", async () => {
  const internals = window as unknown as Internals;
  delete internals.__TAURI_INTERNALS__;
  const native = vi.spyOn(window, "confirm").mockReturnValueOnce(false).mockReturnValueOnce(true);

  await expect(confirmAction("Delete?")).resolves.toBe(false);
  await expect(confirmAction("Delete?")).resolves.toBe(true);
  expect(native).toHaveBeenCalledWith("Delete?");
});
