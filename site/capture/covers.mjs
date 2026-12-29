// Draws every sleeve in records.mjs as characters, to public/img/covers/<slug>.webp (needs Chrome and cwebp).
import { execFileSync } from "node:child_process";
import { mkdtempSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium } from "playwright-core";
import { records } from "./records.mjs";

const out = new URL("./covers/", import.meta.url).pathname;
mkdirSync(out, { recursive: true });
const tmp = mkdtempSync(join(tmpdir(), "covers-"));
const browser = await chromium.launch({ channel: "chrome" });
const page = await browser.newPage({ viewport: { width: 600, height: 600 } });
await page.setContent("<style>body{margin:0}</style><canvas width=600 height=600></canvas>");
for (const { slug, artist, title, ink, field } of records) {
  await page.evaluate(([source, ink, artist, title]) => {
    const field = eval(`(${source})`);
    const ctx = document.querySelector("canvas").getContext("2d");
    const [cols, rows, ramp] = [38, 25, " .:-=+*#%@"];
    ctx.globalAlpha = 1;
    ctx.fillStyle = "#0d0e12";
    ctx.fillRect(0, 0, 600, 600);
    ctx.textBaseline = "middle";
    ctx.textAlign = "center";
    ctx.font = "700 22px Menlo";
    ctx.fillStyle = ink;
    for (let r = 0; r < rows; r += 1) for (let c = 0; c < cols; c += 1) {
      const v = Math.min(1, Math.max(0, field(((c + 0.5) / cols) * 2 - 1, ((r + 0.5) / rows) * 2 - 1)));
      ctx.globalAlpha = 0.35 + v * 0.65;
      ctx.fillText(ramp[Math.round(v * 9)], 30 + ((c + 0.5) * 540) / cols, 26 + ((r + 0.5) * 500) / rows);
    }
    ctx.globalAlpha = 1;
    ctx.font = "700 25px Menlo";
    ctx.textAlign = "left";
    ctx.fillText(artist.toLowerCase(), 30, 566);
    ctx.textAlign = "right";
    if ((artist + title).length < 33) ctx.fillText(title.toLowerCase(), 570, 566);
  }, [field.toString(), ink, artist, title]);
  const png = join(tmp, `${slug}.png`);
  await page.screenshot({ path: png });
  execFileSync("cwebp", ["-quiet", "-q", "82", png, "-o", join(out, `${slug}.webp`)]);
}
await browser.close();
