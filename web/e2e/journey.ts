/**
 * `just e2e`: the user's journeys in a real browser, on a mock stack of its own. Search Soulseek from the palette, link a
 * pasted Discogs address, then open a record, hunt it, download what was found, and check that real tagged files arrived
 * in the library. A peer that refuses and a release Discogs does not have are part of it.
 *
 * Everything between the page and the mock is the real thing: the daemon, its jobs and store, the slskd and Discogs
 * adapters, ffmpeg, tags and filing. KEEP=1 leaves the stack up afterwards (`DSS_DEV_RUN=e2e just dev status`).
 */
import { mkdirSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

// Read by run.ts as it loads: this run never touches the one somebody is using.
process.env.DSS_DEV_RUN ??= "e2e";
const { eventually, launchBrowser, openApp, query, root, startRun, stopRun } = await import("./run.ts");

const ALBUM = { artist: "Otto Brandvik", title: "Glaswerk", tracks: 4 };
const REFUSED = { artist: "Halcyon Relay", title: "Slow Orbit", tracks: 4 };

const check = (good: boolean, what: string) => {
  if (!good) {
    throw new Error(what);
  }
  console.log(`✓ ${what}`);
};

const run = startRun(["--slskd", "mock", "--discogs", "mock"]);
const shots = join(root, ".dev/shots");
mkdirSync(shots, { recursive: true });
const browser = await launchBrowser();
const { page, problems } = await openApp(browser, run, "/library");

page.setDefaultTimeout(10_000);

const counts = (title: string) =>
  query(
    run,
    `SELECT filed_count AS filed, source_count AS sources, status FROM releases WHERE title = '${title}'`,
  )[0] as { filed: number; sources: number; status: string };

const openRecord = async ({ artist, title }: typeof ALBUM) => {
  await page
    .getByRole("link", { name: /^Collection/ })
    .first()
    .click();
  await page.getByRole("searchbox", { name: "Search artists and titles" }).fill(title);
  await page.getByRole("link", { name: `${artist} — ${title}` }).click();
  await page.getByRole("heading", { level: 1, name: title }).waitFor();
  check(true, `${title} opens from a search in the library`);
};

const hunt = async ({ title, tracks }: typeof ALBUM) => {
  await page.getByRole("button", { name: "Start hunting" }).click();
  await page.getByRole("button", { name: `Download ${String(tracks)}` }).waitFor({ timeout: 30_000 });
  check(counts(title).sources > 0, `the hunt found ${String(counts(title).sources)} sources for ${title}`);
};

/** How many searches reached Soulseek so far. */
const searchesSent = async () => {
  const mock = (await (await fetch(String(run.mockUrl))).json()) as { requests: string[] };
  return mock.requests.filter((each) => each === "POST /api/v0/searches").length;
};

const paletteToSoulseek = async ({ artist, title }: typeof ALBUM) => {
  const before = await searchesSent();
  // Meta on every system: the app does not listen to Ctrl+K.
  await page.keyboard.press("Meta+k");
  const palette = page.getByRole("dialog", { name: "Search releases and tracks" });
  await palette.getByRole("textbox").fill(title);
  await palette.getByRole("option", { name: `Release ${artist} — ${title}` }).waitFor();
  check(
    (await searchesSent()) === before,
    "typing in the palette lists the library and sends nothing to Soulseek",
  );
  await palette.getByRole("button", { name: `Search Soulseek for “${title}”` }).click();
  await page
    .getByRole("list", { name: "Soulseek results" })
    .getByText("mock-flac")
    .waitFor({ timeout: 30_000 });
  check(
    (await searchesSent()) === before + 1,
    "its Soulseek action runs one Manual search and lists the peers",
  );
};

/** One address pasted over the other: the answer to the first must never be linked to the second. */
const pasteDiscogsLinks = async () => {
  const field = page.getByRole("textbox", { name: "Release title" });
  for (const record of [ALBUM, REFUSED]) {
    const [row] = query(run, `SELECT discogs_id AS id FROM releases WHERE title = '${record.title}'`);
    await field.fill(`https://www.discogs.com/release/${String(row?.id)}-pasted`);
    await eventually(
      `the link becomes ${record.title}`,
      async () => (await field.inputValue()) === record.title || undefined,
    );
  }
  check(true, "each pasted Discogs link becomes its own release");
};

const pasteUnknownRelease = async () => {
  await page.getByRole("link", { name: "Manual search" }).first().click();
  await page
    .getByRole("textbox", { name: "Release title" })
    .fill("https://www.discogs.com/release/999999999");
  await page.getByRole("alert").getByText("Discogs has no release 999999999").waitFor();
  check(
    await page.getByRole("button", { name: "Search", exact: true }).isDisabled(),
    "an unknown release says so",
  );
};

try {
  await paletteToSoulseek(ALBUM);
  await pasteDiscogsLinks();
  await openRecord(ALBUM);
  await hunt(ALBUM);
  await page.getByRole("button", { name: `Download ${String(ALBUM.tracks)}` }).click();
  await eventually(
    `${ALBUM.title} is filed`,
    () => counts(ALBUM.title).filed === ALBUM.tracks || undefined,
    60_000,
  );
  check(counts(ALBUM.title).status === "complete", `${ALBUM.title} is complete in the store`);
  await page.getByText("Complete", { exact: true }).first().waitFor();
  check(true, "the page says Complete without a reload");

  const files = readdirSync(run.library, { recursive: true, encoding: "utf8" }).filter((each) =>
    each.endsWith(".flac"),
  );
  check(files.length === ALBUM.tracks, `${String(files.length)} FLAC files are in the library`);
  const first = readFileSync(join(run.library, files[0] ?? ""));
  check(
    first.subarray(0, 4).toString() === "fLaC" && first.includes(ALBUM.artist) && first.includes(ALBUM.title),
    "a file on disk is real audio, tagged with the artist and the title",
  );

  // Every peer refuses: nothing may be filed, and the page has to stay usable.
  for (const peer of ["mock-flac", "mock-mp3"]) {
    await fetch(`${String(run.mockUrl)}/peers/${peer}`, { method: "PATCH", body: '{"transfer":"reject"}' });
  }
  await openRecord(REFUSED);
  await hunt(REFUSED);
  await page.getByRole("button", { name: `Download ${String(REFUSED.tracks)}` }).click();
  const failed = `SELECT count(*) AS n FROM transfers t JOIN releases r ON r.id = t.release_id
                   WHERE r.title = '${REFUSED.title}' AND t.failure = 'peer_refused'`;
  await eventually("the refusal is recorded", () => Number(query(run, failed)[0]?.n) > 0 || undefined);
  check(counts(REFUSED.title).filed === 0, "a refused download files nothing");

  check(problems.length === 0, `no errors in the browser${problems.map((each) => `\n    ${each}`).join("")}`);

  // Last: the refusal is an HTTP error, which the browser reports.
  await pasteUnknownRelease();
} catch (error) {
  await page.screenshot({ path: join(shots, "e2e-failure.png") });
  console.error(`✗ ${String(error)}`);
  console.error(`  page      ${page.url()}, ${join(shots, "e2e-failure.png")}`);
  console.error(`  problems  ${problems.join("; ") || "none in the browser"}`);
  console.error(
    readFileSync(run.log ?? run.viteLog, "utf8")
      .trimEnd()
      .split("\n")
      .slice(-25)
      .join("\n"),
  );
  process.exitCode = 1;
} finally {
  await browser.close();
  if (process.env.KEEP !== "1") {
    await stopRun(run);
  }
}
