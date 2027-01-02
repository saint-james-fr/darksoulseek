# Contributing

Issues and pull requests are welcome. A few house rules keep the core reviewable:

- Open an issue first for anything larger than a bug fix or a docs change, so the shape can be agreed before the code.
- Use conventional commits (`feat:`, `fix:`, `docs:`, `refactor:`, `test:`, `chore:`), one commit per finished unit.
- Run `just check` before pushing. Every PR runs the slskd contract; a push to `develop` adds the corpus and the full tests.
- The README, `deploy/README.md` and the site describe the **latest release**, because that is what people can download. A
  PR for a new feature updates the in-app Help, which ships with it. Its public docs wait in a draft PR that is merged on
  [release day](docs/agents/ci.md#release-day).
- Never commit `.env`, `data/`, CSV files or anything from a real library. Use a worktree per concurrent branch.

## Set up

You need:

- **Rust 1.95** — pinned by `rust-toolchain.toml`; `rustup` picks it up automatically.
- **Node 26** (`.nvmrc`) and **Yarn 1.22**.
- **just** — the task runner every command below uses.
- **ffmpeg** on `PATH` for artwork work.
- **cargo-nextest**, **cargo-deny** and **cargo-machete** 0.9.1 for the checks, **python3** and **sqlite3** for the dev scripts.
- **Google Chrome** — for `just e2e` and `just dev shot`.
- **Docker** — only for `just dev-web`, which runs slskd in a container.

```bash
git clone https://github.com/saint-james-fr/darksoulseek.git
cd darksoulseek
yarn --cwd web install --frozen-lockfile
just sidecar && just ffmpeg   # the programs the desktop app bundles (macOS and Windows)
just dev-desktop
```

The quickest complete app is `just dev up`: daemon, UI, and mock versions of slskd and Discogs, with no account and no
Docker. [`docs/agents/dev-stack.md`](docs/agents/dev-stack.md) explains it.

`just dev-web` gives you the browser UI instead: Vite on 5180, the daemon on 6767, and a Docker slskd on 5030.
Both dev modes use an isolated store under `.dev/` and never touch your real library or the app you actually use.
The store is seeded from the production one once, read-only, and no flag points a dev build at your live library.
Add `--scratch-db --scratch-library` for a throwaway run.

| Command               | What it does                                                                                 |
| --------------------- | -------------------------------------------------------------------------------------------- |
| `just dev up`         | The whole app in the background, outside services mocked. `just dev` lists the rest.         |
| `just e2e`            | The user's journeys in a real browser, on a mock stack of their own.                         |
| `just dev-desktop`    | Tauri app on an isolated dev store and library.                                              |
| `just dev-web`        | Browser UI + local daemon + Docker slskd (`--scratch-db --scratch-library` for a clean run). |
| `just check-changed`  | Fast gate for the diff: fmt, clippy, types, lint and the touched tests.                      |
| `just check`          | Full gate before a push or a release.                                                        |
| `just test <filter>`  | One test or a group, across Rust and web.                                                    |
| `just fix`            | rustfmt, clippy `--fix`, ESLint, Prettier and Stylelint.                                     |
| `just bindings`       | Regenerate `web/src/shared/ipc/bindings.ts` after an IPC change.                             |
| `just sidecar`        | Stage the pinned slskd binary and `wwwroot` for the desktop bundle.                          |
| `just ffmpeg`         | Stage the pinned FFmpeg 9.1 executable for the desktop bundle.                               |
| `just verify-release` | The release gate: check, corpus, release benches, container contract, advisories.            |
| `just sync-version`   | Propagate `VERSION` into Cargo, Tauri and `web/package.json`.                                |

Concurrent work happens in worktrees, one branch and one `target/` per agent:
`just worktree add feat/my-thing`. See [`docs/agents/concurrent-sessions.md`](docs/agents/concurrent-sessions.md).

## Tests

The suite is layered, and each layer exists for a different bug:

- **Domain table tests** in `crates/domain` cover the rules, input by input.
- **User journeys** in `crates/core/tests/scenarios` run the real core (`handle`, jobs, SQLite) with fakes for slskd,
  Discogs, the filesystem, ffmpeg and the clock.
- **A corpus of curated offers** and download cases (`crates/core/tests/fixtures/corpus`) keeps ranking honest against
  real-world file names; `scripts/check-corpus.sh` is a ratchet.
- **A Docker contract suite** exercises a real slskd (`just test-contract`, needs `DSS_ALLOW_NETWORK_TESTS=1`).
  `just test-mock` holds the mock slskd to the same suite.
- **Browser journeys** (`just e2e`) go from sign-in to a tagged file on disk, through the real daemon.

```bash
just test                          # Rust + web
just test rank                     # one filter across both
just check-changed                 # while iterating
just check                         # before pushing to develop
```

## Modules

| Path             | Package        | Responsibility                                                                                 |
| ---------------- | -------------- | ---------------------------------------------------------------------------------------------- |
| `crates/domain`  | `domain`       | The release aggregate and the pure `decide` function: rules, ranking, plans. No I/O, no clock. |
| `crates/core`    | `dss-core`     | Store, `handle`, job runner, and the adapters to slskd, Discogs, the filesystem and ffmpeg.    |
| `crates/api`     | `dss-api`      | The command surface without a transport, shared by Tauri IPC and the daemon's HTTP routes.     |
| `crates/runtime` | `dss-runtime`  | Paths, posture, secrets and the long-running loops both shells run.                            |
| `crates/daemon`  | `dss-daemon`   | `darksoulseekd`: HTTP server, auth, SSE, backups and the admin CLI.                            |
| `crates/testkit` | `dss-testkit`  | A scenario world that runs the real core with every out-of-process system faked.               |
| `src-tauri`      | `darksoulseek` | The desktop shell: window, folder pickers, bundled slskd.                            |
| `web`            | —              | The Vue 3 + Tailwind 4 UI used by both the desktop app and the browser.                        |

Design rules worth knowing before changing anything:

- **Functional core, imperative shell.** `decide` is pure; `release::handle` is the only writer of release state. It
  loads, decides and saves in one transaction, and enqueues follow-up jobs in that same transaction.
- **States are enums with data per variant**, never flags plus optional fields. The SQLite schema mirrors them with
  `CHECK` constraints, so an impossible combination cannot be stored.
- **No real I/O by default.** Real adapters are constructed only by the shells; tests and the scenario harness use
  fakes. A rule lives in `decide` with a table test, not in a job.
- **One release aggregate.** A release is loaded and saved whole (~10 tracks), so acquisition state cannot be half
  updated.

The 2.x line is a ground-up Rust + Tauri + Vue rewrite. The legacy Electron/Node app is kept on the `electronjs` branch; it
is not part of this codebase.

[`AGENTS.md`](AGENTS.md) has the full invariants and says where each kind of change goes. It is written for AI agents and
useful to anyone changing the core.

## The README's images

They come from the site and its demo, with made-up records, so no real artist or sleeve appears:

```bash
npm --prefix site ci && yarn --cwd web install
site/build.sh /tmp/site
node site/capture/readme.mjs /tmp/site   # docs/images
node site/capture/shots.mjs /tmp/site    # site/public/img/screens
```

They need Chrome, `cwebp` and `img2webp`. Take them from a build of the latest release, see
[`site/README.md`](site/README.md#between-two-releases).
