# Concurrent agents (worktrees)

A second concurrent agent gets its **own worktree and branch**: separate working files, separate index, separate
`target/`, one shared `.git`. `just worktree` is the harness; `docs/agents/check-pipeline.md` still governs the gate.

```bash
just worktree list                        # branch, dirty count, ahead/behind develop, target size, web deps
just worktree add feat/my-thing           # .worktrees/feat-my-thing, branch from origin/develop
just worktree add fix/x main              # …from another base
just worktree remove feat-my-thing        # refuses when the worktree is dirty
```

`.worktrees/` is gitignored. A worktree is disposable: land the branch on `develop`, then remove it.

## What a worktree does and does not isolate

| Resource | Isolated by the worktree | Still shared, or still yours to do |
|---|---|---|
| Files + index | own checkout and branch; `check-changed` sees only this branch | `git fetch` updates refs for every worktree; don't move a branch another agent has checked out |
| `target/` | own build dir, seeded at `worktree add` with an APFS copy-on-write clone of the main checkout's `target/` (2–5G logical, blocks shared) | never share one directory: `CARGO_TARGET_DIR` across checkouts reintroduces the bogus “field missing” artifact. Cargo rebuilds this worktree's crates; registry deps are reused |
| `web/node_modules` | own copy (~265M), cloned when `web/yarn.lock` matches the main checkout | otherwise run `yarn --cwd web install --frozen-lockfile`; `dev-web` and `check-changed` die without it |
| `dist/` | own copy, seeded like `target/` | the Tauri build script needs `dist/sidecar` and `dist/ffmpeg`; if the main checkout has none, run `just sidecar` and `just ffmpeg` |
| `.dev/` store + library | own sandbox under `<worktree>/.dev` | seeding still reads the production store once, read-only |
| Ports | **nothing** — the same defaults | give every concurrent `dev-web` its own four: `PORT`, `VITE_PORT`, `SLSKD_PORT`, `SLSKD_WEB_PORT` |
| Docker engine | own container, named for its checkout and PID | cleanup removes a container only when its `dev.sh` PID is gone, so a sibling worktree's engine survives |
| Desktop app | own store; debug builds skip single-instance | two `dev-desktop` runs coexist, each rebuilding its own binary |

## Machine budget

`.cargo/config.toml` caps Cargo at **4 jobs** locally (`[build] jobs = 4`) so a cold `check-changed` does not spawn
a `rustc` per core, drive the load average past 60 and drag the laptop into swap. Worktrees inherit the same cap.
Override for a one-off when nothing else is running: `CARGO_BUILD_JOBS=8 just check`. The seeded `target/` keeps
the first check in a new worktree from recompiling the whole dependency graph.

Optional, per machine: `sccache` reuses compiled registry crates when the seed does not match (another `Cargo.lock`,
after `just clean`). Do **not** set `rustc-wrapper = "sccache"` directly: sccache runs what it cannot cache
(incremental crates, tests, bins, proc-macros) outside Cargo's jobserver, one thread per core for each `rustc`, which
defeats the 4-job cap. Point `rustc-wrapper` in `~/.cargo/config.toml` at a small script that sends only cacheable
crates to sccache and runs `rustc` directly for the rest. Keep it out of this repo's `.cargo/config.toml`: CI and the
Windows release build use that file too.

## Dev runs

One `dev-web` per port set: the engine ports are `SLSKD_PORT` / `SLSKD_WEB_PORT` because the defaults (5030/50300)
are what make a second default run fail.

```bash
PORT=6768 VITE_PORT=5181 SLSKD_PORT=5031 SLSKD_WEB_PORT=50301 \
  just dev-web --scratch-db --scratch-library
```

Prefer the scratch store and library for agents; `.dev/` is fine when the work needs a seeded store. `dev-reset`
and `just clean` act on the worktree you run them in — never on a sibling's.

## Same clone, no worktrees

When worktrees are refused, the checkout is shared and this table is the contract:

| Resource | Risk | Mitigation |
|----------|------|------------|
| `target/` | stale or mixed incremental artifacts; bogus “field missing” errors | `cargo clean -p domain -p dss-core -p dss-testkit`; never share `target/` across clones |
| `.dev/desktop`, `.dev/web` | one agent resets or seeds while another runs | **`dev-web --scratch-db`** per session; `just dev-reset` only when the user asks |
| Dev ports | second server fails bind | distinct `PORT` / `VITE_PORT` / `SLSKD_PORT` / `SLSKD_WEB_PORT` per session |
| Git working tree | `check-changed` sees **all** uncommitted files, not per-agent | commit or stash between agents; expect wider test scope while trees are dirty |

## What not to do

- Two `dev-web` runs on one port set.
- Two agents running **`just dev-web`** on default ports without coordinating.
- **`just clean`** in another worktree, or while its compile is running.
- **A dev run writing the production store or library** — the `--real-db` / `--real-library` flags were removed; dev
  is always sandboxed. Do not add a way back in; the rule in `.cursor/rules/no-live-app-testing.mdc` still applies
  to every live-data operation.
- Committing `.worktrees/` (ignored) or sharing `target/`.
