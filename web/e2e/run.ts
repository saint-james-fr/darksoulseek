/** The dev run `scripts/dev.sh` started in this checkout: where it is, how to sign in, and a browser on it. */
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";

import { chromium, type Browser, type BrowserContextOptions, type Page } from "playwright-core";

export const root = new URL("../../", import.meta.url).pathname;
const runFile = join(root, ".dev/run", `${process.env.DSS_DEV_RUN ?? "web"}.json`);

/** Written by `scripts/dev.sh` once everything answers. */
export type Run = {
  pid: number;
  ui: string;
  daemon: string;
  slskd: "docker" | "mock";
  slskdUrl: string;
  discogs: "real" | "mock";
  mockUrl: string | null;
  container: string | null;
  username: string;
  password: string;
  store: string;
  library: string;
  downloads: string;
  log: string | null;
  viteLog: string;
};

const alive = (pid: number) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};

export const currentRun = (): Run | undefined => {
  if (!existsSync(runFile)) {
    return undefined;
  }
  const run = JSON.parse(readFileSync(runFile, "utf8")) as Run;
  return alive(run.pid) ? run : undefined;
};

/** Starts the stack in the background and comes back once it is ready. The script prints why when it cannot. */
export const startRun = (flags: readonly string[]): Run => {
  try {
    execFileSync(join(root, "scripts/dev.sh"), ["web", "--detach", ...flags], { stdio: "inherit" });
  } catch {
    process.exit(1); // the script has said why
  }
  const run = currentRun();
  if (run === undefined) {
    throw new Error("the dev stack stopped right after it started");
  }
  return run;
};

const pause = (ms: number) => new Promise((done) => setTimeout(done, ms));

export const stopRun = async (run: Run) => {
  process.kill(run.pid, "SIGTERM");
  for (let waited = 0; alive(run.pid) && waited < 20_000; waited += 200) {
    await pause(200);
  }
};

/** Asks until the answer is good, and says what it was waiting for when it never is. */
export const eventually = async <T>(
  what: string,
  ask: () => T | undefined | Promise<T | undefined>,
  ms = 30_000,
) => {
  const end = Date.now() + ms;
  for (;;) {
    const answer = await ask();
    if (answer !== undefined) {
      return answer;
    }
    if (Date.now() > end) {
      throw new Error(`never happened in ${String(ms / 1000)} s: ${what}`);
    }
    await pause(250);
  }
};

/** Signs in and returns a caller for the commands in `crates/api/src/commands.rs`. */
export const signIn = async (run: Run) => {
  const answer = await fetch(`${run.daemon}/login`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ username: run.username, password: run.password }),
  });
  if (!answer.ok) {
    throw new Error(`the daemon refused ${run.username}: HTTP ${String(answer.status)}`);
  }
  const cookie = (answer.headers.getSetCookie()[0] ?? "").split(";")[0] ?? "";
  return async (command: string, args = "{}") => {
    const reply = await fetch(`${run.daemon}/api/${command}`, {
      method: "POST",
      headers: { "content-type": "application/json", cookie },
      body: args,
    });
    return { ok: reply.ok, status: reply.status, text: await reply.text() };
  };
};

/** One read-only query on this run's own store. */
export const query = (run: Run, sql: string) => {
  const store = new DatabaseSync(run.store, { readOnly: true });
  try {
    return store.prepare(sql).all();
  } finally {
    store.close();
  }
};

/** The installed Chrome, headless: no browser download, and no window taken from the user. */
export const launchBrowser = () => chromium.launch({ channel: "chrome" });

/** A page signed in through the form, and everything that went wrong on it. */
export const openApp = async (
  browser: Browser,
  run: Run,
  route: string,
  options: BrowserContextOptions = {},
) => {
  const page = await (await browser.newContext(options)).newPage();
  const problems: string[] = [];
  let signedIn = false;
  page.on("pageerror", (error) => problems.push(`page error: ${error.message}`));
  page.on("console", (message) => {
    if (signedIn && message.type() === "error") {
      problems.push(`console: ${message.text()}`);
    }
  });
  page.on("response", (answer) => {
    // Before the sign-in every command answers 401: that is how the app knows to show the form.
    if (signedIn && answer.status() >= 400) {
      problems.push(`HTTP ${String(answer.status())}: ${new URL(answer.url()).pathname}`);
    }
  });
  await page.goto(`${run.ui}/#${route}`);
  await page.getByLabel("Username").fill(run.username);
  await page.getByLabel("Password").fill(run.password);
  signedIn = true;
  await page.getByRole("button", { name: "Sign in" }).click();
  await page.getByLabel("Password").waitFor({ state: "detached" });
  await settle(page);
  return { page, problems };
};

/** The app keeps an event stream open, so the network never goes idle: the page is done when its skeletons are gone. */
const settle = async (page: Page) => {
  await page.waitForFunction(() => document.querySelector("main") !== null);
  await page.waitForFunction(() => document.querySelector('[aria-busy="true"]') === null, undefined, {
    timeout: 5_000,
  });
  await page.evaluate(() => document.fonts.ready.then(() => undefined));
};
