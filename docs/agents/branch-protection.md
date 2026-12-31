# Branch protection and repo safety

Repo: **saint-james-fr/darksoulseek** (public, personal account). Default branch: **`develop`** (integration trunk);
`main` holds releases only.

## Branch rules

A public repo has rulesets on the free plan. `main` has one; an admin bypasses it on release day to move it to the released
commit ([ci.md](ci.md#release-day)). See what is set now with `gh api repos/saint-james-fr/darksoulseek/rulesets`.

What `develop` and `main` should require:

1. A pull request before merging (no direct push).
2. The status checks **`gate (rust)`**, **`gate (web)`** and **`slskd contract`** (the job names in `check.yml`).
3. A branch that is up to date before merging.
4. No force-push and no deletion.

## Already applied via API (2026-12-03, merge prefs confirmed 2026-12-20)

| Setting | Value |
|---------|--------|
| Merge methods | **Rebase and merge** + merge commit on; **squash off** |
| Delete head branch on merge | **On** |

### How we merge PRs

**Default: rebase and merge** — linear `develop`, one commit per PR commit, no merge commit on the trunk.

| GitHub / CLI | Result on `develop` |
|--------------|---------------------|
| **Rebase and merge** (`gh pr merge --rebase`) | Linear history; replayed commits get **new SHAs** |
| Create a merge commit (`gh pr merge --merge`) | **Avoid** unless you explicitly want a merge bubble |
| Squash and merge | **Disabled** on the repo |

**Syncing a PR branch with `develop`:** rebase onto `develop`, do not merge `develop` into the PR branch (keeps review diffs clean and matches how we land PRs).

```bash
git fetch origin develop && git checkout <branch> && git rebase origin/develop && git push --force-with-lease
```

| Check workflow `permissions` | `contents: read` on both jobs |
| Default `GITHUB_TOKEN` workflow permissions | **Read**; cannot approve PRs |
| Dependabot vulnerability alerts | **Enabled** (PUT) |
| Deploy keys / webhooks | **0** |

## Actions hardening (review in UI)

**Settings → Actions → General**

- **Fork pull request workflows:** require approval for first-time contributors (recommended).
- **Workflow permissions:** keep **read** repository contents (already set).
- **Allow actions:** consider **Allow *saint-james-fr* and select actions** instead of **all**, once you maintain an allowlist (checkout, rust-toolchain, etc.).

Workflows do not use `pull_request_target` or elevated tokens — fork PRs run with limited secrets by default.

## Secret scanning

A public repo has GitHub **secret scanning** and **push protection**: keep both on. **GitGuardian** also reads every PR.
Never commit `.env` or Soulseek or Discogs secrets.

## Collaborators

| User | Role | Risk without a rule on the branch |
|------|------|--------------------------------|
| `saint-james-fr` | admin | Can push to `main` |
| `turkenberg` | **write** | Can push to `main` without PR |

Where a rule is missing: agree as a team to **PR-only** to `main`, or downgrade collaborators to **triage** / **read** if they should not land code.

## Agent checklist before merge

1. `gh pr checks` — **gate (rust)**, **gate (web)** and **slskd contract** green.
2. Merge with **`gh pr merge <n> --rebase`**, not `--merge` or `--squash`.
3. Close linked issue after merge with regression test named in the comment.