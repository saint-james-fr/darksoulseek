/**
 * The two services darksoulseek talks to, on one loopback port: slskd's HTTP API (`/api/v0`) and Discogs' (`/discogs`).
 * `scripts/dev.sh` starts it; nothing here reaches the internet.
 *
 * The app's real adapters talk to it, so it answers on the wire as slskd 0.26 does: recorded error bodies come from
 * `crates/core/tests/fixtures/slskd`, and `just test-mock` runs the same contract suite as the real slskd. Downloads are
 * real audio files with the announced size and length, so the app's own checks, tagging and filing run on them.
 *
 * Mock Discogs serves the made-up records of the public demo. Mock peers share those, plus every release in the dev
 * store, so a real Discogs collection can be hunted too. A record's `sources` says how its peers behave.
 *
 *   GET   /mock                 this state: engine, peers, the last requests
 *   PUT   /mock/engine          {"state": "ready" | "logged_out" | "down"}
 *   PATCH /mock/peers/:name     {"online"?, "freeSlot"?, "queueLength"?, "transfer"?: "ok" | "stall" | "reject"}
 *
 * Usage: node web/e2e/mock-services.ts --port 5030 --downloads DIR --cache DIR [--store app.db] [--logged-out]
 *        The slskd API key comes from MOCK_SLSKD_KEY.
 */
import { execFile } from "node:child_process";
import { randomUUID } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, readFileSync, renameSync, statSync } from "node:fs";
import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { parseArgs, promisify } from "node:util";

const run = promisify(execFile);
const root = new URL("../../", import.meta.url).pathname;

const { values: options } = parseArgs({
  options: {
    port: { type: "string" },
    downloads: { type: "string" },
    cache: { type: "string" },
    store: { type: "string" },
    "logged-out": { type: "boolean", default: false },
  },
});
const need = (name: "port" | "downloads" | "cache"): string => {
  const value = options[name];
  if (value === undefined) {
    throw new Error(`--${name} is needed`);
  }
  return value;
};
const port = Number(need("port"));
const downloads = need("downloads");
const cache = need("cache");
const apiKey = process.env.MOCK_SLSKD_KEY ?? "";
if (apiKey === "") {
  throw new Error("MOCK_SLSKD_KEY is not set");
}
mkdirSync(cache, { recursive: true });

// ---- What exists -----------------------------------------------------------------------------------------------

type Sources = "rich" | "mix" | "mp3" | "floor" | "length" | "fake" | "queue" | "none";
type DemoRecord = {
  artist: string;
  title: string;
  year: number;
  genre: string;
  style: string;
  label: string;
  cat: string;
  format: string;
  tracks: string[];
  scope: "collection" | "wantlist" | "other";
  sources: Sources;
};
type Track = { title: string; seconds: number };
type Shared = { artist: string; title: string; tracks: Track[]; sources: Sources };

const FIRST_ID = 900_001;
const records = JSON.parse(readFileSync(join(root, "web/src/demo/records.json"), "utf8")) as DemoRecord[];
/** Short, so audio is quick to make, and over the 30 seconds below which the app checks no size. */
const secondsOf = (index: number) => 40 + index * 3;
const catalog = records.map((record, index) => ({ id: FIRST_ID + index, ...record }));

/** Made-up records first, then what the dev store knows from the real Discogs. */
const shared = (): Shared[] => {
  const made = catalog.map((record) => ({
    ...record,
    tracks: record.tracks.map((title, index) => ({ title, seconds: secondsOf(index) })),
  }));
  if (options.store === undefined || !existsSync(options.store)) {
    return made;
  }
  const store = new DatabaseSync(options.store, { readOnly: true });
  try {
    const rows = store
      .prepare(
        `SELECT r.id, r.artist, r.title, t.title AS track, t.duration_ms AS ms
           FROM releases r JOIN tracks t ON t.release_id = r.id
          WHERE r.discogs_id IS NULL OR r.discogs_id NOT BETWEEN ? AND ?
          ORDER BY r.id, t.ordinal`,
      )
      .all(FIRST_ID, FIRST_ID + catalog.length - 1) as {
      id: number;
      artist: string;
      title: string;
      track: string;
      ms: number | null;
    }[];
    const known = new Map<number, Shared>();
    for (const row of rows) {
      const release = known.get(row.id) ?? {
        artist: row.artist,
        title: row.title,
        tracks: [],
        sources: "rich",
      };
      release.tracks.push({ title: row.track, seconds: Math.round((row.ms ?? 210_000) / 1000) });
      known.set(row.id, release);
    }
    return [...made, ...known.values()];
  } finally {
    store.close();
  }
};

// ---- Peers -----------------------------------------------------------------------------------------------------

type Peer = {
  online: boolean;
  freeSlot: boolean;
  queueLength: number;
  uploadSpeed: number;
  /** What a requested file does: arrive, stay queued for ever, or be refused. */
  transfer: "ok" | "stall" | "reject";
};
const peer = (change: Partial<Peer> = {}): Peer => ({
  online: true,
  freeSlot: true,
  queueLength: 0,
  uploadSpeed: 2_400_000,
  transfer: "ok",
  ...change,
});
const peers = new Map<string, Peer>([
  ["mock-flac", peer()],
  ["mock-mp3", peer({ freeSlot: false, queueLength: 12, uploadSpeed: 800_000 })],
  ["mock-partial", peer({ uploadSpeed: 1_800_000 })],
  ["mock-low", peer({ uploadSpeed: 300_000 })],
  ["mock-wrong", peer()],
  ["mock-stuck", peer({ freeSlot: false, queueLength: 41, transfer: "stall" })],
]);

/** `kbps` is what an MP3 really holds; `claims` is what the peer says it holds. */
type Folder = {
  peer: string;
  extension: "flac" | "mp3";
  kbps?: number;
  claims?: number;
  offBy?: number;
  share?: number;
};
const flac: Folder = { peer: "mock-flac", extension: "flac" };
const mp3: Folder = { peer: "mock-mp3", extension: "mp3", kbps: 320 };
const folders: Record<Sources, Folder[]> = {
  rich: [flac, mp3],
  mix: [mp3, { peer: "mock-partial", extension: "flac", share: 0.6 }],
  mp3: [mp3],
  floor: [{ peer: "mock-low", extension: "mp3", kbps: 128 }],
  length: [{ ...mp3, peer: "mock-wrong", offBy: 74 }],
  fake: [{ peer: "mock-wrong", extension: "mp3", kbps: 128, claims: 320 }, flac],
  queue: [{ ...flac, peer: "mock-stuck" }, flac],
  none: [],
};

// ---- Audio -----------------------------------------------------------------------------------------------------

const bundled = join(root, "dist/ffmpeg/ffmpeg");
const ffmpeg = existsSync(bundled) ? bundled : "ffmpeg";
const making = new Map<string, Promise<string>>();

/** One file per length and quality, kept between runs: quiet noise, so a FLAC weighs what real music does. */
const audio = (extension: "flac" | "mp3", seconds: number, kbps = 320): Promise<string> => {
  const name = extension === "flac" ? `${String(seconds)}.flac` : `${String(seconds)}-${String(kbps)}.mp3`;
  const path = join(cache, name);
  const known = making.get(name);
  if (known !== undefined) {
    return known;
  }
  const made = (async () => {
    if (!existsSync(path)) {
      const half = join(cache, `.${randomUUID()}.${extension}`);
      const source = `anoisesrc=r=44100:a=0.05:s=1:d=${String(seconds)}`;
      const codec = extension === "flac" ? ["-sample_fmt", "s16"] : ["-b:a", `${String(kbps)}k`];
      await run(ffmpeg, ["-v", "error", "-f", "lavfi", "-i", source, "-ac", "2", ...codec, half]);
      renameSync(half, path);
    }
    return path;
  })();
  making.set(name, made);
  return made;
};

// ---- Searching -------------------------------------------------------------------------------------------------

const words = (text: string) =>
  text
    .normalize("NFKD")
    .replace(/\p{M}/gu, "")
    .toLowerCase()
    .split(/[^\p{L}\p{N}*]+/u)
    .filter((word) => word !== "");

/** Soulseek's rule: every word is somewhere in the path, and a leading star stands for any start of a word. */
const matches = (path: string, asked: readonly string[]) => {
  const held = words(path);
  return asked.every((word) =>
    word.startsWith("*") ? held.some((each) => each.endsWith(word.slice(1))) : held.includes(word),
  );
};

type SharedFile = {
  filename: string;
  size: number;
  extension: string;
  bitRate: number | null;
  bitDepth: number | null;
  sampleRate: number;
  length: number;
  isLocked: boolean;
  code: number;
};
/** What each offered path is made of, for the download that follows. */
const offered = new Map<string, string>();
const safe = (text: string) => text.replace(/[\\/:*?"<>|]/g, "_");

const answer = async (text: string) => {
  const asked = words(text);
  const found = new Map<string, SharedFile[]>();
  for (const release of shared()) {
    for (const folder of folders[release.sources]) {
      if (peers.get(folder.peer)?.online !== true) {
        continue;
      }
      const directory = `Music\\${safe(release.artist)} - ${safe(release.title)}`;
      const held = release.tracks.slice(0, Math.ceil(release.tracks.length * (folder.share ?? 1)));
      for (const [index, track] of held.entries()) {
        const filename = `${directory}\\${String(index + 1).padStart(2, "0")} ${safe(track.title)}.${folder.extension}`;
        if (asked.length === 0 || !matches(filename, asked)) {
          continue;
        }
        const length = Math.max(1, track.seconds + (folder.offBy ?? 0));
        const made = await audio(folder.extension, length, folder.kbps);
        offered.set(`${folder.peer}\n${filename}`, made);
        const lossless = folder.extension === "flac";
        const files = found.get(folder.peer) ?? [];
        files.push({
          filename,
          size: statSync(made).size,
          extension: lossless ? "" : folder.extension,
          bitRate: lossless ? null : (folder.claims ?? folder.kbps ?? 320),
          bitDepth: lossless ? 16 : null,
          sampleRate: 44_100,
          length,
          isLocked: false,
          code: 1,
        });
        found.set(folder.peer, files);
      }
    }
  }
  return [...found].map(([username, files]) => ({
    username,
    files,
    fileCount: files.length,
    lockedFiles: [],
    lockedFileCount: 0,
    hasFreeUploadSlot: peers.get(username)?.freeSlot ?? false,
    queueLength: peers.get(username)?.queueLength ?? 0,
    uploadSpeed: peers.get(username)?.uploadSpeed ?? 0,
    token: 1,
  }));
};

// ---- slskd -----------------------------------------------------------------------------------------------------

type Reply = { status: number; body?: unknown };
const ok = (body: unknown, status = 200): Reply => ({ status, body });
const nothing = (status: number): Reply => ({ status });
const recorded = (name: string): unknown =>
  JSON.parse(readFileSync(join(root, "crates/core/tests/fixtures/slskd", `${name}.json`), "utf8"));

type Search = { text: string; state: string; responses: Awaited<ReturnType<typeof answer>> };
type Transfer = {
  id: string;
  batchId: string;
  username: string;
  filename: string;
  size: number;
  destination: string;
  requestedAt: string;
  startedAt: number;
  ended?: string;
};
const SEARCH_MS = 600;
const TRANSFER_MS = 1_500;
const searches = new Map<string, Search>();
const transfers = new Map<string, Transfer>();
let engine: "ready" | "logged_out" | "down" = options["logged-out"] ? "logged_out" : "ready";

const startSearch = (body: { id: string; searchText: string }): Reply => {
  if (body.searchText.trim() === "") {
    return ok(recorded("start_search_blank_400"), 400);
  }
  if (searches.has(body.id)) {
    return ok(recorded("start_search_reused_id_500"), 500);
  }
  const search: Search = { text: body.searchText, state: "InProgress", responses: [] };
  searches.set(body.id, search);
  if (engine !== "ready") {
    search.state = "Completed, Errored";
    return ok(recorded("start_search_logged_out_409"), 409);
  }
  setTimeout(() => {
    answer(search.text).then(
      (responses) => {
        if (search.state === "InProgress") {
          search.responses = responses;
          search.state = "Completed, TimedOut";
        }
      },
      (error: unknown) => {
        console.error("mock: the search could not be answered", error);
        search.state = "Completed, Errored";
      },
    );
  }, SEARCH_MS);
  return ok(searchView(body.id, search));
};

const searchView = (id: string, search: Search) => ({
  id,
  searchText: search.text,
  state: search.state,
  isComplete: search.state !== "InProgress",
  responseCount: search.responses.length,
  fileCount: search.responses.reduce((sum, each) => sum + each.fileCount, 0),
  lockedFileCount: 0,
  // slskd 0.26 sends the answers on /responses only.
  responses: [],
});

/** Moves a transfer to where the clock says it is, and lands its file when it arrives. */
const transferView = (transfer: Transfer) => {
  const how = peers.get(transfer.username);
  const progress = (Date.now() - transfer.startedAt) / TRANSFER_MS;
  const queued = how?.transfer === "stall" || progress < 0.2;
  if (transfer.ended === undefined && !queued && progress >= 1) {
    const made = offered.get(`${transfer.username}\n${transfer.filename}`);
    if (made === undefined || statSync(made).size !== transfer.size) {
      // slskd aborts a transfer whose real size differs from the one asked for.
      transfer.ended = "Completed, Aborted";
    } else {
      const folder = join(downloads, transfer.destination);
      mkdirSync(folder, { recursive: true });
      copyFileSync(made, join(folder, transfer.filename.split("\\").at(-1) ?? "download"));
      transfer.ended = "Completed, Succeeded";
    }
  }
  const state = transfer.ended ?? (queued ? "Queued, Remotely" : "InProgress");
  const done = state === "Completed, Succeeded" ? 1 : queued ? 0 : Math.min(progress, 0.99);
  return {
    id: transfer.id,
    batchId: transfer.batchId,
    username: transfer.username,
    filename: transfer.filename,
    size: transfer.size,
    state,
    bytesTransferred: Math.round(transfer.size * done),
    requestedAt: transfer.requestedAt,
  };
};

const batchView = (id: string, rows: Transfer[]) => ({
  id,
  transfers: rows.map(transferView),
  options: { destination: rows[0]?.destination },
});

type Enqueue = {
  id: string;
  username: string;
  files: { filename: string; size: number }[];
  options: { destination: string };
};
const enqueue = (body: Enqueue): Reply => {
  const how = peers.get(body.username);
  if (how?.online !== true) {
    return ok(`User ${body.username} appears to be offline`, 404);
  }
  const rows = body.files.map((file) => ({
    id: randomUUID(),
    batchId: body.id,
    username: body.username,
    ...file,
    destination: body.options.destination,
    requestedAt: new Date().toISOString(),
    startedAt: Date.now(),
    ...(how.transfer === "reject" ? { ended: "Completed, Rejected" } : {}),
  }));
  for (const row of rows) {
    const busy = [...transfers.values()].some(
      (each) => each.username === row.username && each.filename === row.filename && each.ended === undefined,
    );
    if (busy) {
      return ok({ batch: null, failures: [{ filename: row.filename, message: "Already in progress" }] });
    }
    transfers.set(row.id, row);
  }
  return ok({ batch: batchView(body.id, rows), failures: [] }, 201);
};

const downloadsView = () =>
  [...new Set([...transfers.values()].map((each) => each.username))].map((username) => ({
    username,
    directories: [
      {
        directory: "Music",
        files: [...transfers.values()].filter((each) => each.username === username).map(transferView),
      },
    ],
  }));

const slskd = (method: string, path: string[], body: unknown): Reply => {
  const [area, id = "", tail, last] = path;
  const search = searches.get(id);
  switch (`${method} ${area ?? ""}`) {
    case "GET application":
      return ok({ version: { current: "mock" } });
    case "GET server":
      return ok(recorded(engine === "ready" ? "server_logged_in" : "server_logged_out"));
    case "POST searches":
      return startSearch(body as Parameters<typeof startSearch>[0]);
    case "GET searches":
      if (search === undefined) {
        return nothing(404);
      }
      return ok(tail === "responses" ? search.responses : searchView(id, search));
    case "PUT searches":
      if (search?.state === "InProgress") {
        search.state = "Completed, Cancelled";
      }
      return nothing(search === undefined ? 404 : 200);
    case "DELETE searches":
      return nothing(searches.delete(id) ? 204 : 404);
    case "POST transfers":
      return enqueue(body as Enqueue);
    case "GET transfers": {
      if (tail !== "batches") {
        return ok(downloadsView());
      }
      const rows = [...transfers.values()].filter((each) => each.batchId === last);
      return rows.length === 0 ? nothing(404) : ok(batchView(last ?? "", rows));
    }
    case "DELETE transfers": {
      const transfer = transfers.get(last ?? "");
      if (transfer === undefined) {
        return nothing(404);
      }
      transfer.ended ??= "Completed, Cancelled";
      return nothing(204);
    }
    default:
      return nothing(404);
  }
};

// ---- Discogs ---------------------------------------------------------------------------------------------------

const USER = "mock-collector";
const PER_PAGE = 100;

const described = (record: (typeof catalog)[number]) => {
  const [name = "Vinyl", ...descriptions] = record.format.split(", ");
  return {
    id: record.id,
    title: record.title,
    year: record.year,
    thumb: "",
    cover_image: "",
    genres: [record.genre],
    styles: [record.style],
    artists: [{ name: record.artist, join: "" }],
    labels: [{ name: record.label, catno: record.cat }],
    formats: [{ name, qty: "1", descriptions }],
  };
};

const listed = (scope: "collection" | "wantlist") =>
  catalog
    .filter((record) => record.scope === scope)
    .map((record, index) => ({
      id: record.id,
      date_added: new Date(Date.UTC(2026, 0, 28 - index)).toISOString(),
      basic_information: described(record),
    }));

const discogs = (path: string[], query: URLSearchParams): Reply => {
  const pagination = { page: 1, pages: 1, per_page: PER_PAGE };
  const record = catalog.find((each) => String(each.id) === path[1]);
  switch (path[0] ?? "") {
    case "oauth":
      return ok({ id: 1, username: USER });
    case "users":
      return path[2] === "wants"
        ? ok({ pagination, wants: listed("wantlist") })
        : ok({ pagination, releases: listed("collection") });
    case "releases":
      return record === undefined
        ? ok({ message: "Release not found." }, 404)
        : ok({
            ...described(record),
            images: [],
            tracklist: record.tracks.map((title, index) => ({
              type_: "track",
              position: String(index + 1),
              title,
              duration: `${String(Math.floor(secondsOf(index) / 60))}:${String(secondsOf(index) % 60).padStart(2, "0")}`,
            })),
          });
    case "database": {
      const asked = words(query.get("q") ?? "");
      const results = catalog
        .filter((each) => matches(`${each.artist} ${each.title}`, asked))
        .slice(0, Number(query.get("per_page") ?? PER_PAGE))
        .map((each) => ({
          id: each.id,
          title: `${each.artist} - ${each.title}`,
          year: String(each.year),
          label: [each.label],
          format: each.format.split(", "),
          catno: each.cat,
          thumb: "",
          cover_image: "",
        }));
      return ok({ pagination, results });
    }
    case "masters":
      return ok({ pagination, versions: [] });
    default:
      return ok({ message: "The requested resource was not found." }, 404);
  }
};

// ---- Control and HTTP ------------------------------------------------------------------------------------------

const requests: string[] = [];

const control = (method: string, path: string[], body: unknown): Reply => {
  if (method === "PUT" && path[0] === "engine") {
    const { state } = body as { state?: string };
    if (state !== "ready" && state !== "logged_out" && state !== "down") {
      return ok("state is ready, logged_out or down", 400);
    }
    engine = state;
  } else if (method === "PATCH" && path[0] === "peers") {
    const known = peers.get(path[1] ?? "");
    if (known === undefined) {
      return ok(`no such peer; there are ${[...peers.keys()].join(", ")}`, 404);
    }
    Object.assign(known, body);
  } else if (method !== "GET") {
    return nothing(404);
  }
  return ok({ engine, peers: Object.fromEntries(peers), searches: searches.size, requests });
};

const readBody = async (request: IncomingMessage): Promise<unknown> => {
  const chunks: Buffer[] = [];
  for await (const chunk of request) {
    chunks.push(chunk as Buffer);
  }
  const text = Buffer.concat(chunks).toString("utf8");
  return text === "" ? undefined : JSON.parse(text);
};

const respond = async (request: IncomingMessage): Promise<Reply | "hang up"> => {
  const url = new URL(request.url ?? "/", "http://mock");
  const [area, ...path] = url.pathname.split("/").filter(Boolean).map(decodeURIComponent);
  const method = request.method ?? "GET";
  const body = await readBody(request);
  if (area === "mock") {
    return control(method, path, body);
  }
  requests.push(`${method} ${decodeURIComponent(url.pathname)}${url.search}`);
  requests.splice(0, requests.length - 50);
  if (area === "discogs") {
    return (request.headers.authorization ?? "").startsWith("Discogs token=")
      ? discogs(path, url.searchParams)
      : ok({ message: "You must authenticate to access this resource." }, 401);
  }
  if (area !== "api") {
    return nothing(404);
  }
  if (engine === "down") {
    return "hang up";
  }
  return request.headers["x-api-key"] === apiKey ? slskd(method, path.slice(1), body) : nothing(401);
};

const send = (response: ServerResponse, reply: Reply | "hang up") => {
  if (reply === "hang up") {
    response.destroy();
    return;
  }
  response.writeHead(reply.status, { "content-type": "application/json" });
  response.end(reply.body === undefined ? undefined : JSON.stringify(reply.body));
};

createServer((request, response) => {
  respond(request).then(
    (reply) => {
      send(response, reply);
    },
    (error: unknown) => {
      console.error("mock:", request.method, request.url, error);
      send(response, ok(String(error), 500));
    },
  );
}).listen(port, "127.0.0.1", () => {
  console.log(`mock slskd and Discogs on http://127.0.0.1:${String(port)} (GET /mock)`);
});
