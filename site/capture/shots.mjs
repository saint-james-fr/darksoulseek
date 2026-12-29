// Takes the site's screenshots from the demo, so they show the real UI. Needs Chrome and cwebp.
//   ./build.sh /tmp/site && node capture/shots.mjs /tmp/site            all of them
//   node capture/shots.mjs /tmp/site release                            only the ones whose name contains "release"
import { execFileSync } from "node:child_process";
import { mkdtempSync } from "node:fs";
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { extname, join } from "node:path";
import { chromium } from "playwright-core";

const [built, only = ""] = process.argv.slice(2);
const img = new URL("../public/img/screens/", import.meta.url).pathname;
const TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".webp": "image/webp", ".png": "image/png" };

const click = (page, name, role = "button") => page.getByRole(role, { name }).first().click();
const go = async (page, route) => { await page.evaluate((hash) => { location.hash = hash; }, route); await page.waitForTimeout(700); };
const shots = [
  { name: "library", route: "/library" },
  { name: "release", route: "/release/1" },
  { name: "sources", route: "/release/1", act: (page) => click(page, /sources/i) },
  { name: "transfers", route: "/release/1", act: async (page) => {
    await click(page, /^Download/);
    await go(page, "/library"); // a new release page, with a fresh button
    await go(page, "/release/16");
    await click(page, /^Download/);
    await go(page, "/transfers");
    await page.waitForTimeout(1500);
  } },
  { name: "maintenance", route: "/library/maintenance", act: async (page) => { await click(page, "Scan the library"); await page.waitForTimeout(2000); } },
  { name: "auto", route: "/auto", act: (page) => page.getByRole("switch").first().click() },
];

const server = createServer(async (request, response) => {
  const path = join(built, new URL(request.url, "http://x").pathname.replace(/\/$/, "/index.html"));
  const body = await readFile(path).catch(() => null);
  response.writeHead(body ? 200 : 404, { "content-type": TYPES[extname(path)] ?? "text/plain" }).end(body);
}).listen(0, "127.0.0.1");
await new Promise((done) => server.once("listening", done));
const tmp = mkdtempSync(join(tmpdir(), "shots-"));
const browser = await chromium.launch({ channel: "chrome" });
try {
  await Promise.all(shots.filter((shot) => shot.name.includes(only)).map(async ({ name, route, act }) => {
    const context = await browser.newContext({ viewport: { width: 1240, height: 780 }, deviceScaleFactor: 2, colorScheme: "dark", locale: "en-GB", reducedMotion: "reduce" });
    const page = await context.newPage();
    page.on("pageerror", (error) => console.error(name, error.message));
    await page.goto(`http://127.0.0.1:${server.address().port}/demo/#${route}`);
    await click(page, "Hide");
    await page.waitForLoadState("networkidle");
    if (act) await act(page);
    await page.waitForTimeout(500);
    const png = join(tmp, `${name}.png`);
    await page.screenshot({ path: png });
    execFileSync("cwebp", ["-quiet", "-q", "84", png, "-o", join(img, `${name}.webp`)]);
    await context.close();
  }));
} finally {
  await browser.close();
  server.close();
}
