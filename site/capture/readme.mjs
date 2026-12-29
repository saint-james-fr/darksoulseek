// Takes the README's images from the built site and demo, to docs/images. Needs Chrome, cwebp and img2webp.
//   ./build.sh /tmp/site && node capture/readme.mjs /tmp/site            all of them
//   node capture/readme.mjs /tmp/site banner                             only the ones whose name contains "banner"
// The README also uses the screenshots that shots.mjs takes.
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { extname, join } from "node:path";
import { chromium } from "playwright-core";

const [built, only = ""] = process.argv.slice(2);
const out = new URL("../../docs/images/", import.meta.url).pathname;
const tmp = mkdtempSync(join(tmpdir(), "readme-"));
const TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".webp": "image/webp", ".png": "image/png", ".woff2": "font/woff2" };

const server = createServer(async (request, response) => {
  const path = join(built, new URL(request.url, "http://x").pathname.replace(/\/$/, "/index.html"));
  const body = await readFile(path).catch(() => null);
  response.writeHead(body ? 200 : 404, { "content-type": TYPES[extname(path)] ?? "text/plain" }).end(body);
}).listen(0, "127.0.0.1");
await new Promise((done) => server.once("listening", done));
const base = `http://127.0.0.1:${server.address().port}`;

const webp = (png, name) => execFileSync("cwebp", ["-quiet", "-q", "86", png, "-o", join(out, `${name}.webp`)]);
const button = (page, name) => page.getByRole("button", { name }).first();
const openDemo = async (page, route) => {
  await page.goto(`${base}/demo/#${route}`);
  await button(page, "Hide").click();
  await page.mouse.move(0, 0); // off the chart the button was covering, or its tooltip opens
  await page.waitForLoadState("networkidle");
};

/** The site's opening, cut to a banner, with the project's one-line pitch. */
const banner = async (page) => {
  await page.goto(base);
  await page.addStyleTag({ content: "nav, .hero .button, .top { display: none !important } .hero { min-height: 0 !important; height: 500px !important } .hero p { max-width: none !important; white-space: nowrap }" });
  await page.evaluate(() => {
    document.querySelector(".hero h1").innerHTML = "Link Discogs<br>to Soulseek";
    document.querySelector(".hero p").innerHTML = "Syncs with Discogs, searches Soulseek,<br>names and tags your files.";
    window.dispatchEvent(new Event("resize"));
  });
  await page.waitForTimeout(1500);
  await page.locator(".hero").screenshot({ path: join(tmp, "banner.png") });
  webp(join(tmp, "banner.png"), "banner");
};

/** Five files offered for one track, judged by the site's copy of the app's rules. */
const checks = async (page) => {
  await page.goto(base);
  await page.evaluate(async () => {
    const { OFFERS, verdictOf } = await import("/app.js");
    const why = {
      title: ["Wrong track", "The Discogs title is not in the name."],
      length: ["Wrong version", "More than five seconds off: a radio edit."],
      fake: ["Fake", "A real 320 would weigh about 17 MB."],
      floor: ["Too low", "Real, but under your quality floor."],
      null: ["Taken", "Everything fits. Named, tagged and filed."],
    };
    const tiers = { mp3_320: "MP3 320", mp3_low: "Low MP3", flac: "FLAC" };
    const rows = OFFERS.map((offer) => {
      const verdict = verdictOf(offer), [stamp, reason] = why[verdict];
      const time = `${Math.floor(offer.seconds / 60)}:${String(offer.seconds % 60).padStart(2, "0")}`;
      return `<li class="${verdict === null ? "yes" : ""}"><div><b>${offer.name}</b><span>${tiers[offer.tier]} · ${time} · ${(offer.bytes / 1e6).toFixed(1)} MB</span></div><div><i>${stamp}</i><span>${reason}</span></div></li>`;
    });
    document.body.innerHTML = `<style>
      #checks { width: 1000px; padding: 34px 40px 40px; background: #0b0a09; color: #d9ceb6; font: 400 19px/1.45 var(--mono) }
      #checks p { font-size: 22px; margin-bottom: 20px; max-width: none } #checks ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 10px }
      #checks li { display: grid; grid-template-columns: 370px 1fr; gap: 28px; align-items: center; padding: 10px 22px; background: #1b1814 }
      #checks li b { display: block; font-size: 21px } #checks span { display: block; color: #a89e88 }
      #checks i { display: block; font: 400 42px/.95 var(--blackletter); color: var(--rubric) }
      #checks .yes { background: #14335e; color: #eaf6ff } #checks .yes i { color: #eaf6ff } #checks .yes span { color: #b9d3f0 }
    </style><div id="checks"><p>You want <b>Long Coal</b>, 7:24. Five people offer a file:</p><ul>${rows.join("")}</ul></div>`;
  });
  await page.waitForTimeout(500);
  await page.locator("#checks").screenshot({ path: join(tmp, "checks.png") });
  webp(join(tmp, "checks.png"), "checks");
};

/** Three pages at phone size, side by side on a transparent ground. */
const phones = async (page) => {
  const shots = [];
  for (const route of ["/library", "/release/1", "/auto"]) {
    const context = await page.context().browser().newContext({ viewport: { width: 390, height: 780 }, deviceScaleFactor: 2, isMobile: true, hasTouch: true, colorScheme: "dark", locale: "en-GB", reducedMotion: "reduce" });
    const phone = await context.newPage();
    await openDemo(phone, route);
    await phone.waitForTimeout(500);
    shots.push((await phone.screenshot()).toString("base64"));
    await context.close();
  }
  await page.setContent(`<style>body{margin:0;background:transparent}div{display:flex;gap:36px;padding:4px;width:max-content}img{width:300px;border-radius:30px;outline:3px solid #48484a;display:block}</style><div>${shots.map((shot) => `<img src="data:image/png;base64,${shot}">`).join("")}</div>`);
  await page.waitForTimeout(300);
  await page.locator("div").screenshot({ path: join(tmp, "phones.png"), omitBackground: true });
  webp(join(tmp, "phones.png"), "phones");
};

/** One record from the collection to the library. The page's clock is pushed forward while the files arrive. */
const demo = async (page) => {
  const frames = [];
  const hold = async (ms) => {
    const png = join(tmp, `demo-${String(frames.length).padStart(3, "0")}.png`);
    writeFileSync(png, await page.screenshot());
    frames.push([png, ms]);
  };
  const point = async (target) => {
    const box = await target.boundingBox();
    const [x, y] = [box.x + Math.min(box.width / 2, 120), box.y + box.height / 2];
    const from = await page.evaluate(() => window.at ?? [900, 700]);
    for (let i = 1; i <= 8; i += 1) {
      const ease = 1 - (1 - i / 8) ** 3;
      await page.mouse.move(from[0] + (x - from[0]) * ease, from[1] + (y - from[1]) * ease);
      await hold(45);
    }
    await hold(260);
    await page.mouse.down();
    await hold(200);
    await page.mouse.up();
    await page.waitForTimeout(450);
  };
  await page.clock.install();
  await openDemo(page, "/library");
  await page.evaluate(() => {
    const dot = document.body.appendChild(document.createElement("div"));
    dot.style.cssText = "position:fixed;z-index:99999;width:26px;height:26px;margin:-13px;border-radius:50%;background:#fff9;border:2px solid #fff;box-shadow:0 1px 6px #000a;pointer-events:none;left:900px;top:700px";
    addEventListener("mousemove", (e) => { window.at = [e.clientX, e.clientY]; dot.style.left = `${e.clientX}px`; dot.style.top = `${e.clientY}px`; }, true);
    addEventListener("mousedown", () => { dot.style.background = "#0a84ff"; }, true);
    addEventListener("mouseup", () => { dot.style.background = "#fff9"; }, true);
  });
  await page.waitForTimeout(400);
  await hold(1500);
  await point(page.getByRole("link", { name: /Kindling/ }).first());
  await hold(1500);
  await point(button(page, /sources/i));
  await hold(2600);
  await point(page.getByRole("button", { name: /^Download/ }).last());
  await button(page, /close/i).click();
  await page.waitForTimeout(400);
  await page.mouse.wheel(0, 170);
  await page.waitForTimeout(300);
  for (let i = 0; i < 60; i += 1) {
    await hold(200);
    if ((await page.getByText("Complete", { exact: true }).count()) > 0) break;
    await page.clock.runFor(1000);
    await page.waitForTimeout(60);
  }
  await page.mouse.wheel(0, -400);
  await page.waitForTimeout(300);
  await hold(2600);
  execFileSync("img2webp", ["-loop", "0", "-min_size", "-lossy", "-q", "72", "-m", "4", ...frames.flatMap(([png, ms]) => ["-d", String(ms), png]), "-o", join(out, "demo.webp")]);
  console.log("demo", frames.length, "frames", frames.reduce((sum, [, ms]) => sum + ms, 0) / 1000, "s");
};

mkdirSync(out, { recursive: true });
const browser = await chromium.launch({ channel: "chrome" });
try {
  await Promise.all(Object.entries({ banner, checks, phones, demo }).filter(([name]) => name.includes(only)).map(async ([name, take]) => {
    const context = await browser.newContext({ viewport: { width: 1240, height: 780 }, deviceScaleFactor: name === "demo" ? 1.5 : 2, colorScheme: "dark", locale: "en-GB", reducedMotion: "reduce" });
    context.setDefaultTimeout(5000);
    const page = await context.newPage();
    page.on("pageerror", (error) => { console.error(name, error.message); process.exitCode = 1; });
    await take(page);
    await context.close();
  }));
} finally {
  await browser.close();
  server.close();
}
