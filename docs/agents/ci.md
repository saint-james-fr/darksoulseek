# CI and the issue workflow

PRs run **Check** (parallel **gate** legs + **slskd contract**). Issues: [triage-labels](triage-labels.md), [issue-tracker](issue-tracker.md).

## Check workflow (`/.github/workflows/check.yml`)

| Job | Runs | Local mirror |
|-----|------|----------------|
| **gate (rust)** | `scripts/check-ci.sh rust` | PR: `just check-changed` (Rust half) + advisories; push **develop**: `just check` Rust + `scripts/check-corpus.sh` + advisories |
| **gate (web)** | `scripts/check-ci.sh web` | PR: `just check-changed` (web half); push **develop**: `just check` web half |
| **slskd contract** | `DSS_ALLOW_NETWORK_TESTS=1 just test-contract` | same |
| **local stack** (not required) | `just test-mock`, `just e2e`: the stack agents run locally still starts, and the journeys pass | same |

**PRs** use `scripts/check.sh changed` against the PR base (`origin/$GITHUB_BASE_REF...HEAD`), and fail when that diff
cannot be read. Rust: fmt, `cargo check` of the whole workspace with its tests, clippy on the touched crates,
IPC bindings when they can change. Web: types, lint, the site's rules, and the Vitest files that import what the
PR changed. **Corpus**, **workspace nextest** and **machete** run only on the **push to `develop`**. Agents still run
**`just check-changed`** locally, which includes nextest on the touched crates.

`scripts/check.sh sides` tells the workflow which leg has work, so there is one set of path rules.

The contract pulls Docker on every PR (parallel job), and runs alone every Monday: slskd can change without a commit here.

## PR wall-clock (typical)

| Diff | `gate (rust)` | `gate (web)` | `slskd contract` | Wall |
|------|---------------|--------------|------------------|------|
| Web only | ~15s (skips toolchain) | ~1–2 min + the tests of what changed | ~1.5 min | **~2–3 min** |
| Docs / scripts only | ~15s | ~15s | ~1.5 min | **~2 min** |
| Any Rust | ~5–12 min plus Tauri's system packages (**no nextest** on PR) | parallel | ~1.5 min | **~6–14 min** |

Same pattern as **corpus**: a PR proves compile + lint + contract; the **push to `develop`** runs workspace nextest +
corpus. Online precedent: [Zed selective `rdeps()`](https://github.com/zed-industries/zed/blob/main/.github/workflows/run_tests.yml), [nextest archive + partition](https://nexte.st/docs/ci-features/partitioning/) if we need faster full-suite wall-clock later.

## Agent habits

- Iterate: `just check-changed`
- Before push to **develop**: `just check` + `scripts/check-corpus.sh` (matches post-merge gate)
- `gh pr checks` must show **gate (rust)**, **gate (web)**, and **slskd contract** green

## Release workflow (`/.github/workflows/release.yml`)

Triggers on a **`v*` tag** (publishes), on **manual dispatch** (rehearsal by default: `publish=false`) and **every night
on `develop`** (rehearsal). Every job builds the same commit SHA that **prepare** resolves; the tag must equal `v<VERSION>`.

| Job | Runs |
|-----|------|
| **prepare** | Resolves tag/version/SHA; refuses a tag that disagrees with `VERSION`, and a publish from any commit but the tagged one. |
| **verify release gate** | `just verify-release` (full check, corpus, release benches, slskd contract, release symbols, advisories). |
| **desktop** | macOS arm64 and x64 (both on `macos-15-intel`), Windows x64 (`windows-2022`). Stages the sidecar and FFmpeg, verifies the bundled ffmpeg (thumbnail, remux, attached cover), builds DMG / NSIS + MSI, runs the packaged boot smoke on macOS x64 and the real `slskd.exe` sidecar test on Windows. The two Mac jobs also build the Mac daemons. |
| **smoke (macOS arm64)** | Installs the arm64 DMG on an Apple silicon runner, checks its ffmpeg and boots the app. A failure blocks the release; no runner available does not. Skipped when the arm64 app was built on Apple silicon: the desktop job already started it. |
| **daemon** | `darksoulseekd` release builds for Linux x64 and Windows x64, as `.tar.gz`. |
| **server image** | Builds `deploy/Dockerfile` for linux/amd64, runs the smoke on it; pushes `ghcr.io/<owner>/darksoulseek:<version>` and `:latest` when publishing. |
| **publish** | Waits for the smoke (`scripts/await-arm64-smoke.sh`), collects artifacts, writes `SHA256SUMS.txt`, creates/updates the GitHub Release with `.github/release-notes/<tag>.md`. |

Keep a release fast and dependable:

- **Nothing that must finish needs an Apple silicon runner.** GitHub often has none and cancels the job after 15 minutes
  (2.2.1 needed four attempts). The arm64 app and daemon are cross-compiled on Intel; only the smoke wants a real one.
- **Intel Macs can run short too**, so the release asks for two, not four, and `release-retry.yml` runs jobs that got no
  machine again, up to four times. It leaves a job that really failed alone.
- **The nightly rehearsal fills the Cargo caches.** A tag can only read caches saved on the default branch, so only
  `develop` saves them (`save-if`). Without them every release compiles from nothing.
- **The nightly rehearsal is also the only check that builds the desktop bundle.** If it is red, do not tag.
- **One failed job**: `gh run rerun <run-id> --failed`. The app and the image wait until every build passes.

### Release day

First merge the draft PRs that hold the public docs of this release's features, and write
`.github/release-notes/v<VERSION>.md`: both must be in the tagged commit.

1. **Native arm64 build (optional, maintainer's Mac).** Cross-compiling the arm64 desktop on an Intel runner takes over an
   hour. The repo is public, so never leave a self-hosted runner up: start a one-job runner (`release-mac-runner`, a script on
   that Mac) in the background **before** pushing the tag. It sets the repo variable `MACOS_ARM64_RUNNER`, which
   `release.yml` reads once, in **prepare**, and removes it on exit. A re-run keeps that choice: if the arm64 build itself
   has to run again, start the runner again first. Afterwards, check that no run still waits for the `release-mac` label.
2. **Bring `main` to the released commit, without a merge commit:** `git push origin origin/develop:main` (fast-forward; an
   admin bypasses the branch ruleset). A release PR would be rebased, get new SHAs, and make `main` diverge.
3. **Check the server on mele first:** `/healthz` of its `soulseekd` must return the new version. If it does not, do not tag.
4. **Tag that commit** `v<VERSION>` and push the tag.
5. **Publish the site** once the GitHub release exists: `site/deploy.sh` from the tagged commit. Nothing does it for you, and
   until then the site offers the previous version. The script refuses any version but the latest release, and checks the
   live page afterwards.

The desktop pipeline mirrors local release day:

```bash
just verify-release
just sidecar aarch64-apple-darwin        # or x86_64-apple-darwin / x86_64-pc-windows-msvc
just ffmpeg aarch64-apple-darwin
web/node_modules/.bin/tauri build --bundles app dmg
node scripts/verify-packaged-boot.ts target/release/bundle/macos/darksoulseek.app
```

Windows is built on a Windows runner because the sidecar is a Windows `.exe`; `src-tauri/tauri.windows.conf.json`
overrides the bundle targets to `nsis` + `msi`, and the sidecar is resolved as `slskd/slskd.exe` under the resource
directory. Local rehearsal: `gh workflow run release.yml --ref develop -f publish=false`.


## Develop image workflow (`/.github/workflows/develop-image.yml`)

Triggers on `workflow_run` after **Check** completes on `develop`, and only when that run was a **push** and
**succeeded** (i.e. a merged PR that passed the post-merge gate). Builds `deploy/Dockerfile` for linux/amd64 with
the Actions build cache, runs `deploy/smoke-image.sh` on it, and pushes `ghcr.io/<owner>/darksoulseek:develop` plus `:develop-<sha>`; releases remain
the only writers of version tags and `:latest`.

A host wired with `just deploy-server-update` runs a two-minute systemd timer that pulls whatever tag `SOULSEEK_IMAGE`
names and recreates the daemon only when the image changed, so pointing a server at `:develop` makes merged PRs
arrive there automatically.

## Branch protection

The ruleset named `main` covers `main` and `develop`; admins bypass it on release day. Another one protects the `v*` tags.
The required checks are **gate (rust)**, **gate (web)** and **slskd contract**. See [branch-protection.md](branch-protection.md).

## Not on every PR

| What | When |
|------|------|
| Corpus ratchet | Push to **develop** (`gate (rust)` job) |
| Workspace **nextest** | Push to **develop** (`gate (rust)` job) |
| Full workspace `just check` | Push to **develop** |
| Release perf benches | `just verify-release` |
| `smoke-image` | before an image is pushed (develop and release), and by hand |
| macOS Tauri bundle | every night on `develop`, and release day |

Setup: `scripts/ci-setup.sh`, `rust-toolchain.toml`, `.nvmrc`, `web/yarn.lock`. `cargo-machete` 0.9.1 is cached in Actions.