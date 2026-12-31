import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { mockCommands } from "@/shared/ipc/testing";

import { openLibraryPathLog } from "./maintenance-page-open";

/** Opening a log in a browser, where a new tab may be blocked. */

vi.mock("@/shared/ipc", async (original) => ({
  ...(await original<typeof import("@/shared/ipc")>()),
  inShell: () => false,
}));

const saved: string[] = [];

beforeEach(() => {
  saved.length = 0;
  vi.stubGlobal(
    "URL",
    Object.assign(URL, { createObjectURL: () => "blob:log", revokeObjectURL: () => undefined }),
  );
  vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(function (this: HTMLAnchorElement) {
    saved.push(this.download);
  });
  mockCommands({ readLibraryPathLog: () => "a\tb" });
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

it("opens the log in a tab that cannot reach back, and saves nothing", async () => {
  const tab = { opener: window };
  // What a browser does: asked for "noopener", it answers null although the tab opened.
  vi.spyOn(window, "open").mockImplementation((_url, _target, features) =>
    features === "noopener" ? null : (tab as unknown as Window),
  );

  await openLibraryPathLog("renames", undefined);

  expect(tab.opener).toBeNull();
  expect(saved).toEqual([]);
});

it("saves the log when the tab was blocked", async () => {
  vi.spyOn(window, "open").mockReturnValue(null);

  await openLibraryPathLog("deletes", undefined);

  expect(saved).toEqual(["library-deletes.tsv"]);
});
