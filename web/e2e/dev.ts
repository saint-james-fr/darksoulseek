/** `just dev`: start, look into and stop a complete local app. The guide is docs/agents/dev-stack.md. */
import { mkdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

import {
  currentRun,
  launchBrowser,
  openApp,
  query,
  root,
  signIn,
  startRun,
  stopRun,
  type Run,
} from "./run.ts";

const HELP = `just dev <command>: a complete local app for this checkout. Nothing here touches live data.

  up [flags]              start it in the background, and return once it is ready
                            (no flags)        mock slskd + mock Discogs, 26 made-up records, empty library
                            --discogs real    your real collection, read only, in the kept store under .dev/web
                            --slskd docker    the real slskd, signed in with the dev account of .dev.env
  status                  where it is, what is real, and whether each part answers
  shot <route> [--phone] [--light]   open a route in headless Chrome: a PNG, and every error on the page
  api <command> [json]    call a command as the signed-in user: api get_release '{"releaseId":1}'
  sql "<select>"          read this run's store
  mock [path] [json]      read or change the mock peers: mock engine '{"state":"logged_out"}'
  logs [lines]            the daemon's log, the mock's and Vite's
  down                    stop it, and remove what it made (KEEP=1 on up keeps it)

The whole journey in a browser, from sign-in to a tagged file on disk: just e2e
The guide: docs/agents/dev-stack.md`;

const answers = async (url: string) => {
  try {
    return (await fetch(url, { signal: AbortSignal.timeout(5_000) })).status < 500;
  } catch {
    return false;
  }
};

const status = async (run: Run) => {
  const call = await signIn(run);
  const engine = JSON.parse((await call("get_engine_status")).text) as { ready: boolean };
  const settings = JSON.parse((await call("get_settings")).text) as {
    onboardingDone: boolean;
    discogsUsername: string | null;
  };
  const [releases] = query(run, "SELECT count(*) AS n FROM releases");
  const checks: [string, boolean, string][] = [
    ["ui", await answers(run.ui), `${run.ui}/  (login ${run.username} / ${run.password})`],
    ["daemon", await answers(`${run.daemon}/healthz`), run.daemon],
    ["slskd", await answers(`${run.slskdUrl}/api/v0/server`), `${run.slskd}, ${run.slskdUrl}`],
    [
      "soulseek",
      engine.ready || run.slskd === "docker",
      engine.ready ? (run.slskd === "mock" ? "mock peers" : "CONNECTED") : "not connected: searches wait",
    ],
    [
      "discogs",
      settings.discogsUsername !== null,
      `${run.discogs}, ${settings.discogsUsername === null ? "no account connected" : "connected"}`,
    ],
    ["setup", settings.onboardingDone, settings.onboardingDone ? "done" : "open the UI to walk through it"],
  ];
  for (const [name, good, detail] of checks) {
    console.log(`${good ? "✓" : "✗"} ${name.padEnd(9)} ${detail}`);
  }
  console.log(`  store     ${run.store}  (${String(releases?.n)} releases)`);
  console.log(`  library   ${run.library}`);
  console.log(`  log       ${run.log ?? "the terminal that runs just dev-web"}`);
  return checks.every(([, good]) => good);
};

const shot = async (run: Run, args: string[]) => {
  const route = args.find((each) => each.startsWith("/")) ?? "/library";
  const phone = args.includes("--phone");
  const browser = await launchBrowser();
  try {
    const { page, problems } = await openApp(browser, run, route, {
      viewport: phone ? { width: 390, height: 844 } : { width: 1280, height: 800 },
      hasTouch: phone,
      isMobile: phone,
      colorScheme: args.includes("--light") ? "light" : "dark",
      reducedMotion: "reduce",
    });
    const folder = join(root, ".dev/shots");
    mkdirSync(folder, { recursive: true });
    const name = route.replace(/[^a-z0-9]+/gi, "-").replace(/^-|-$/g, "");
    const path = join(folder, `${name}${phone ? "-phone" : ""}.png`);
    await page.screenshot({ path });
    console.log(path);
    console.log(problems.length === 0 ? "no errors on the page" : problems.join("\n"));
    return problems.length === 0;
  } finally {
    await browser.close();
  }
};

const mock = async (run: Run, [path, body]: string[]) => {
  if (run.mockUrl === null) {
    throw new Error("nothing is mocked in this run");
  }
  const method = path === undefined ? "GET" : path.startsWith("peers/") ? "PATCH" : "PUT";
  const answer = await fetch(path === undefined ? run.mockUrl : `${run.mockUrl}/${path}`, {
    method,
    ...(body === undefined ? {} : { body }),
  });
  console.log(JSON.stringify(await answer.json(), null, 2));
  return answer.ok;
};

const logs = (run: Run, lines: number) => {
  for (const path of [run.log, run.viteLog]) {
    if (path !== null) {
      console.log(`== ${path}`);
      console.log(readFileSync(path, "utf8").trimEnd().split("\n").slice(-lines).join("\n"));
    }
  }
  return true;
};

const main = async ([command, ...args]: string[]): Promise<boolean> => {
  const run = currentRun();
  if (command === "up") {
    if (run !== undefined && args.length === 0) {
      console.log("already up");
      return status(run);
    }
    const asked = (flag: string, usual: string) => (args.includes(flag) ? [] : [flag, usual]);
    // A real collection takes minutes to read, so that store is kept; the mock one is made again in seconds.
    return status(startRun([...asked("--slskd", "mock"), ...asked("--discogs", "mock"), ...args]));
  }
  if (command === undefined || command === "help" || command === "--help") {
    console.log(HELP);
    return true;
  }
  if (run === undefined) {
    console.log("not running: just dev up");
    return command === "down";
  }
  switch (command) {
    case "status":
      return status(run);
    case "shot":
      return shot(run, args);
    case "api": {
      const answer = await (await signIn(run))(args[0] ?? "get_settings", args[1]);
      console.log(answer.text);
      return answer.ok;
    }
    case "sql":
      console.log(
        JSON.stringify(query(run, args[0] ?? "SELECT name FROM sqlite_schema WHERE type = 'table'"), null, 2),
      );
      return true;
    case "mock":
      return mock(run, args);
    case "logs":
      return logs(run, Number(args[0] ?? 60));
    case "down":
      await stopRun(run);
      console.log("stopped");
      return true;
    default:
      console.error(`unknown command ${command}\n\n${HELP}`);
      return false;
  }
};

process.exitCode = (await main(process.argv.slice(2))) ? 0 : 1;
