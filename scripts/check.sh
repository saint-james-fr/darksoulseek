#!/usr/bin/env bash
# Usage: check.sh all | changed | sides
#   changed  only what the diff touches: against the PR base on CI, against HEAD otherwise
#   sides    prints rust=true|false and web=true|false, for the workflow to skip a toolchain it does not need
set -uo pipefail

cd "$(dirname "$0")/.."
mode="${1:-all}"
quick=false
[[ "$mode" == "all" ]] || quick=true
# `sides` answers for a push too, and a push runs everything.
[[ "$mode" == "sides" && "${GITHUB_EVENT_NAME:-}" == "push" ]] && quick=false

changed="$(mktemp)"
log="$(mktemp)"
trap 'rm -f "$changed" "$log"' EXIT

# What a diff is taken against. Vitest gets the same answer.
since=HEAD
if [[ "${GITHUB_EVENT_NAME:-}" == "pull_request" && -n "${GITHUB_BASE_REF:-}" ]]; then
  since="origin/${GITHUB_BASE_REF}"
fi

changed_files() {
  if [[ "$since" == HEAD ]]; then
    git diff --name-only HEAD -- . || return 1
  else
    git fetch --no-tags --quiet origin "${GITHUB_BASE_REF}" || return 1
    git diff --name-only "$since...HEAD" -- . || return 1
  fi
  git ls-files --others --exclude-standard -- .
}

touched() { grep -qE "$1" "$changed"; }

rust=true
web=true
if $quick; then
  if ! changed_files | sort -u >"$changed"; then
    echo "✗ cannot tell what changed since $since" >&2
    exit 1
  fi
  rust=false
  web=false
  # Whole folders, not just `.rs`: a migration, a fixture or a snapshot changes what the crate does.
  workspace='^Cargo\.(toml|lock)$|^(clippy|deny|rustfmt|rust-toolchain)\.toml$|^\.cargo/'
  touched "^(crates|src-tauri)/|$workspace" && rust=true
  touched '^(web|site)/' && web=true
fi

if [[ "$mode" == "sides" ]]; then
  printf 'rust=%s\nweb=%s\n' "$rust" "$web"
  exit 0
fi

case "${DSS_CHECK_SIDE:-all}" in
rust) web=false ;;
web) rust=false ;;
all) ;;
*)
  echo "DSS_CHECK_SIDE must be all, rust, or web" >&2
  exit 2
  ;;
esac

failed=0
steps=0

step() {
  local name="$1"
  shift
  steps=$((steps + 1))
  if "$@" >"$log" 2>&1; then
    echo "✓ $name"
  else
    echo "✗ $name"
    tail -n 40 "$log" | sed 's/^/    /'
    failed=1
  fi
}

web_run() { (cd web && yarn -s "$@"); }

bindings_fresh() {
  local fresh status=0
  fresh="$(mktemp)"
  if ! cargo run -q -p darksoulseek --bin export-bindings -- "$fresh"; then
    status=1
  elif ! diff -u web/src/shared/ipc/bindings.ts "$fresh"; then
    echo "Stale bindings: run \`just bindings\`."
    status=1
  fi
  rm -f "$fresh"
  return "$status"
}

# The crates whose own files changed, or the workspace when its configuration did.
touched_packages() {
  packages=()
  local dir
  if ! touched "$workspace"; then
    for dir in domain:domain core:dss-core api:dss-api daemon:dss-daemon runtime:dss-runtime testkit:dss-testkit; do
      touched "^crates/${dir%%:*}/" && packages+=(-p "${dir##*:}")
    done
    touched '^src-tauri/' && packages+=(-p darksoulseek)
  fi
  ((${#packages[@]} > 0)) || packages=(--workspace)
}

if $rust; then
  if ! $quick && [[ -d target ]]; then
    target_kb="$(du -sk target 2>/dev/null | awk '{print $1}')"
    if [[ "${target_kb:-0}" -gt $((15 * 1024 * 1024)) ]]; then
      target_gb=$((target_kb / 1024 / 1024))
      echo "⚠ target/ is ${target_gb}G (budget 15G). Run \`just clean\` — next check rebuilds."
    fi
  fi

  if $quick; then
    touched_packages
    step "rustfmt" cargo fmt --all --check
    # Everything that depends on the change still compiles, tests included. Cargo knows the graph.
    step "cargo check" cargo check --workspace --all-targets --quiet
    step "clippy (touched)" cargo clippy --all-targets --all-features --message-format short --quiet \
      "${packages[@]}" -- -D warnings
    if [[ "${DSS_CHECK_SKIP_NEXTEST:-}" == "1" ]]; then
      echo "- nextest skipped: a PR leaves the full suite to the push on develop"
    else
      step "nextest (touched)" cargo nextest run --no-tests=pass --status-level fail \
        --final-status-level fail --failure-output final --hide-progress-bar "${packages[@]}"
    fi

    if touched '^src-tauri/'; then
      step "clippy (app build)" cargo clippy -p darksoulseek --all-targets \
        --message-format short --quiet -- -D warnings
    fi
    if touched '^crates/domain/Cargo\.toml$'; then
      step "domain has no I/O deps" scripts/check-domain-deps.sh
    fi
    if touched '^(src-tauri|crates/api|web/src/shared/ipc)/'; then
      step "ipc bindings fresh" bindings_fresh
    fi
  else
    step "rustfmt" cargo fmt --all --check
    step "clippy" cargo clippy --workspace --all-targets --all-features --message-format short --quiet -- -D warnings
    step "clippy (app build)" cargo clippy -p darksoulseek --all-targets --message-format short --quiet -- -D warnings
    step "nextest" cargo nextest run --workspace --no-tests=pass --status-level fail --final-status-level fail --failure-output final --hide-progress-bar
    step "domain has no I/O deps" scripts/check-domain-deps.sh
    step "cargo-deny" cargo deny --log-level error check bans licenses sources
    step "cargo-machete" cargo machete
    step "ipc bindings fresh" bindings_fresh
  fi
fi

if $web; then
  step "vue-tsc" web_run typecheck
  step "web lint" web_run lint
  if $quick; then
    step "vitest (changed)" web_run test --changed "$since" --passWithNoTests
    # These read other files by path, which --changed cannot see.
    step "vitest (file readers)" web_run test $(cd web && grep -rl --include='*.test.ts' readFileSync src)
  else
    step "vitest" web_run test
  fi
  step "site rules" node --test site/rules.test.mjs
fi

if ! $quick || touched '^VERSION$|^\.versio'; then
  step "version sync" scripts/check-version-sync.sh
fi
if ! $quick || touched '^deploy/server/|^scripts/test-server-update\.sh$'; then
  step "server update" scripts/test-server-update.sh
fi
if ! $quick; then
  step "file sizes" scripts/check-file-sizes.sh
fi

if ((steps == 0)); then
  echo "- nothing to check in this diff (run \`just check\` before push if behavior changed)"
fi
exit "$failed"
