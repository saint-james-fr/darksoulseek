# The local stack (run it, use it, break it)

One command gives any checkout or worktree a complete app: daemon, UI, slskd, Discogs, signed in and set up.

```bash
just dev up                       # ready in about 10 s once built; picks free ports, prints where everything is
just dev shot /library            # a PNG of a route, and every console, page and HTTP error on it
just dev api get_release '{"releaseId":1}'
just dev sql "select status, count(*) from releases group by 1"
just dev mock peers/mock-flac '{"transfer":"reject"}'
just dev logs
just dev down
just e2e                          # the user's journeys in a real browser, on a stack of their own (about 25 s)
```

**Running any of this needs no permission.** It is sandboxed: its store, library and downloads are in `.dev/` or a temp
folder, it listens on loopback, and nothing reaches the live app. Do not hand back "not tested in the app" for something
this page can do.

## What is real

The daemon, its jobs, SQLite, migrations, the HTTP adapters, ffmpeg, tags, filing and the UI are always the real ones.
Only the two outside services change:

| | `just dev up` (mock, the default) | Real |
|---|---|---|
| slskd + Soulseek | `web/e2e/mock-services.ts`: six peers that answer searches for any record in the store and send real FLAC and MP3 files | `--slskd docker`: the pinned slskd, signed in with the dev account of `.dev.env`, or disconnected without one |
| Discogs | the same process: 26 made-up records, same wire format | `--discogs real`: the owner's collection, read only |
| Store | empty and migrated, gone at `down` (`KEEP=1` keeps it) | `.dev/web`, kept between runs; `--scratch-db` for a throwaway |

`just dev status` says which is which. The mock is not a guess: `just test-mock` runs the contract suite of the real
slskd against it. Change the adapter, and both `just test-mock` and `just test-contract` must agree.

Unlike these, the **audit page** ([verify-ui.md](verify-ui.md)) has fixtures instead of a backend: use it for how a state
looks, never as proof that a feature works.

## Credentials

`dev.sh` finds them, in a worktree too, and never prints them. Nothing to copy, link or export.

- **Discogs**: `DSS_DEV_DISCOGS_TOKEN` in `.dev.env`, then the dev or production store, then `DISCOGS_TOKEN` in `.env`.
- **Soulseek**: `DSS_DEV_SOULSEEK_USER` and `DSS_DEV_SOULSEEK_PASS` in `.dev.env`. One account signs in once: a second
  `--slskd docker` run, in any worktree, disconnects the first.

Files are read from this checkout, then from the main one. If a token is missing, test on the mock, then tell the user
which variable is missing and what could not be checked.

## Testing a feature

1. Logic: the nearest test (`just test <filter>`), written to fail first.
2. `just dev up`, then go through the feature as the user would: `shot`, `api`, or a short script on `web/e2e/run.ts`
   (`currentRun`, `openApp`, `query`, `eventually`).
3. Try what goes wrong: `just dev mock` turns a peer offline, makes it refuse or stall, or logs the engine out.
4. Look behind the page: `just dev sql`, `just dev logs`.
5. Fix and repeat. Vue changes are live; a Rust change rebuilds and restarts the daemon.
6. If the journey matters, add it to `web/e2e/journey.ts`. Run `just e2e`.
7. When the change depends on what the real services answer, run again with `--discogs real` or `--slskd docker`.
8. `just dev down`, `just check-changed`.

In the report, say what ran, what it showed, what was mocked, and what was not checked and why.

## Ask first

- Anything on the live app, its store, the music library, or the server.
- Signing in with the live Soulseek account (the one in `.env`). `dev.sh` refuses the account of this Mac's own install.
- Downloading from real people. Searching with the dev account is fine; the mock covers downloads.
- Writing to Discogs, and wiping a kept store (`just dev-reset`) that the user works in.

## Start order, and when it does not start

Store and migrations → slskd or mock → daemon (`/healthz`) → sign-in and engine key → Discogs and setup → Vite →
`.dev/run/<name>.json`. That file exists only while everything answers; `up` waits for it, and prints the log if a step
dies. `just dev logs` has the rest.

- **`web/node_modules` is missing**: `yarn --cwd web install --frozen-lockfile`.
- **Docker is not running**: only `--slskd docker` needs it.
- **The setup screen shows**: real Discogs without a token. `just dev-web --fresh-db` shows it on purpose.
- **Two stacks in one checkout**: name the second, `DSS_DEV_RUN=other just dev up`, and use the same variable with every
  other `just dev` command.
- **The desktop window** (`just dev-desktop`) is not covered here: use it for native shell bugs only.
