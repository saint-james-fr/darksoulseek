import { readFileSync } from "node:fs";

import { expect, it, vi } from "vitest";

/** Runs the real `public/sw.js` against a fake cache and network. */

type FetchEvent = {
  request: object;
  respondWith: (answer: Promise<unknown>) => void;
  waitUntil: (work: Promise<unknown>) => void;
};

const worker = () => {
  const stored = new Map<string, unknown>();
  const listeners = new Map<string, (event: FetchEvent) => void>();
  let answer = { ok: true, body: "first" };
  const pathOf = (key: string | { url: string }) =>
    typeof key === "string" ? key : new URL(key.url).pathname + new URL(key.url).search;
  const network = vi.fn(() => {
    const { ok, body } = answer;
    return Promise.resolve({ ok, body, clone: () => ({ ok, body }) });
  });
  const cache = {
    put: (key: string | { url: string }, response: unknown) => {
      stored.set(pathOf(key), response);
      return Promise.resolve();
    },
  };
  const kept = new Set(["darksoulseek-v1"]);
  const caches = {
    open: (name: string) => {
      kept.add(name);
      return Promise.resolve(cache);
    },
    keys: () => Promise.resolve([...kept]),
    delete: (name: string) => Promise.resolve(kept.delete(name)),
    match: (key: string | { url: string }) => Promise.resolve(stored.get(pathOf(key))),
  };
  const self = {
    location: { origin: "https://music.example" },
    clients: { claim: () => Promise.resolve() },
    addEventListener: (name: string, listener: (event: FetchEvent) => void) => {
      listeners.set(name, listener);
    },
  };
  // eslint-disable-next-line @typescript-eslint/no-implied-eval, @typescript-eslint/no-unsafe-call -- the worker is a plain script, not a module
  new Function("self", "caches", "fetch", readFileSync("public/sw.js", "utf8"))(self, caches, network);
  return {
    stored,
    network,
    kept,
    activate: async () => {
      let work: Promise<unknown> | undefined;
      listeners.get("activate")?.({
        request: {},
        respondWith: () => undefined,
        waitUntil: (promise) => {
          work = promise;
        },
      });
      await work;
    },
    networkSays: (ok: boolean, body: string) => {
      answer = { ok, body };
    },
    /** The body the worker answered with, or `undefined` when it left the request to the browser. */
    get: async (path: string, mode = "no-cors") => {
      let answered: Promise<unknown> | undefined;
      listeners.get("fetch")?.({
        request: { method: "GET", mode, url: `https://music.example${path}` },
        respondWith: (response) => {
          answered = response;
        },
        waitUntil: () => undefined,
      });
      const response = (await answered) as { body: string } | undefined;
      // The copy is stored on the side of the answer.
      await Promise.resolve();
      await Promise.resolve();
      return response?.body;
    },
  };
};

it("keeps a hashed asset, which never changes under its name", async () => {
  const { get, networkSays, network } = worker();
  expect(await get("/assets/index-abc123.js")).toBe("first");
  networkSays(true, "second");
  expect(await get("/assets/index-abc123.js")).toBe("first");
  expect(network).toHaveBeenCalledTimes(1);
});

it.each(["/library/audio?path=%2Fmusic%2Fa.flac", "/api/get_settings", "/some/new/route"])(
  "leaves %s to the browser and keeps no copy",
  async (path) => {
    const { get, stored } = worker();
    expect(await get(path)).toBeUndefined();
    expect(stored.size).toBe(0);
  },
);

it("answers a page from the network, and from the last good shell when offline", async () => {
  const { get, networkSays, network } = worker();
  expect(await get("/library", "navigate")).toBe("first");
  networkSays(false, "502 Bad Gateway");
  expect(await get("/library", "navigate")).toBe("502 Bad Gateway");
  network.mockRejectedValueOnce(new Error("offline"));
  expect(await get("/library", "navigate")).toBe("first");
});

it("does not take a track opened in its own tab for the shell", async () => {
  const { get, stored } = worker();
  expect(await get("/library/audio?path=%2Fmusic%2Fa.flac", "navigate")).toBeUndefined();
  expect(stored.size).toBe(0);
});

it("drops the cache of 2.5.0, which could hold an error page or a song as the app", async () => {
  const { activate, kept } = worker();
  await activate();
  expect(kept.has("darksoulseek-v1")).toBe(false);
});
