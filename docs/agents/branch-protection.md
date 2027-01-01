# Branch protection and repo safety

Repo: **saint-james-fr/darksoulseek** (public, personal account). Default branch: **`develop`** (integration trunk);
`main` holds releases only.

## Branch rules

A public repo has rulesets on the free plan. The one named `main` covers `main` and `develop`; an admin bypasses it on
release day to move `main` to the released commit ([ci.md](ci.md#release-day)). Another one, `release tags`, lets only an
admin create, move or delete a `v*` tag. See what is set now with `gh api repos/saint-james-fr/darksoulseek/rulesets`.

What `develop` and `main` require:

1. A pull request before merging (no direct push).
2. The status checks **`gate (rust)`**, **`gate (web)`** and **`slskd contract`** (the job names in `check.yml`).
3. No force-push and no deletion.

A branch does not have to be up to date before merging: rebase it yourself.

## Repository settings (checked 2027-01-01)

| Setting | Value |
|---------|--------|
| Merge methods | **Rebase and merge** only |
| Delete head branch on merge | **On** |

### How we merge PRs

**Default: rebase and merge** — linear `develop`, one commit per PR commit, no merge commit on the trunk.

| GitHub / CLI | Result on `develop` |
|--------------|---------------------|
| **Rebase and merge** (`gh pr merge --rebase`) | Linear history; replayed commits get **new SHAs** |
| Create a merge commit (`gh pr merge --merge`) | **Disabled** on the repo |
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

The workflows that run on a PR use a read-only token and no `pull_request_target`, so fork PRs run with limited secrets.
Release, image and issue-label workflows ask for the write scopes they need.

## Secret scanning

GitHub **secret scanning** and **push protection** are free on a public repo and should both be on. Check them in
**Settings → Code security**. **GitGuardian** also reads every PR.
Never commit `.env` or Soulseek or Discogs secrets.

## Collaborators

| User | Role | What the rulesets allow |
|------|------|-------------------------|
| `saint-james-fr` | admin | Bypasses them |
| `turkenberg` | **write** | Lands code through a PR with green checks; cannot push a release tag |

## Agent checklist before merge

1. `gh pr checks` — **gate (rust)**, **gate (web)** and **slskd contract** green.
2. Merge with **`gh pr merge <n> --rebase`**, not `--merge` or `--squash`.
3. Close linked issue after merge with regression test named in the comment.