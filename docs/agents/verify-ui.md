# Browser verification (agents)

**Static gate:** `just check-changed` on `web/` runs **vue-tsc + lint + vitest --changed**.

Tauri desktop is poor target for Cursor browser tools. Use the **ladder** below.

## Policy

**Agents:** start **isolated** servers (`just dev up`, or Vite for audit), without asking. Never assume the user’s tab on 5180.

**User URL:** only when they say the server is up and you may use their session.

## 1. Vitest (default)

Testing Library + `mockCommands`; runs via `check-changed` when tests change.

## 2. Audit harness (mock IPC)

No daemon, no login:

```bash
cd web && yarn dev
```

→ `http://127.0.0.1:5273/audit.html#/<route>` (`web/audit.html` + `src/audit.ts`). The list routes used most:
`#/library`, `#/needs-you`, `#/transfers`, `#/handling`, `#/hunts`. Maintenance is seeded too: open
`#/library/maintenance?lane=names` and click **Scan the library** once, then move between lanes (the laneless
fixtures include `?lane=dupes` for the inspector sheet). `#/setup?audit-onboarding=1` renders onboarding after it is
done, so the setup screen can be audited without resetting the harness. `?audit-update=desktop` or
`=container` on any route shows the update mark and its panel.

The browser-only account screens are there too (`src/audit-auth.ts`): `#/login`, with `?audit-login=first` or `=ended`
for the first start and an ended session; `#/account` for the first-start setup; `#/profile`
for Settings → Profile. Type `wrong`, `throttled` or `down` as the password to see each refusal; the account's current
password is `admin`.

**Narrow layout:** the shell switch is `--breakpoint-shell` (56.25rem / 900px). Emulate a phone at **375×812** and
**390×844** (and 320 once) with touch on; check the rail is a drawer, the header still reaches Search, the transfer
strip and selection bar stack, and no route scrolls sideways. At **1280px** the rail, hover-revealed row actions and
trailing-edge panes must be unchanged.

## 3. The real app

```bash
just dev up                       # daemon, UI, slskd and Discogs, signed in: prints its URL and login
just dev shot /library --phone    # headless Chrome: a PNG, and every error on the page
```

`shot` needs no browser tool. To click through, use a browser tool on the printed URL, or a script on `web/e2e/run.ts`.
Options, real services and state inspection: [dev-stack.md](dev-stack.md).

## Production data is not available to dev

`--real-db` and `--real-library` were removed. Dev always runs on `.dev/<mode>/` (or a scratch folder) and always
files into `.dev` — real downloads are fine, but they never touch the production store or the real library. The
production store is only read once, read-only, to seed a dev copy on first run. Do not reintroduce a flag that
points a dev run at `~/Library/Application Support/...` or at the real music folders.

## Maintenance library seed (rare)

One-off script, not a `just` recipe: `scripts/dev-library-health-demo.sh` (Broadcast fixture under `.dev/health-demo/`). Prefer **`just dev up`** for normal work.

## Completion

Green `check-changed` on web; for a behavior change, the feature used once in `just dev up`; for visual work, a
`just dev shot` or an audit capture that you looked at.
