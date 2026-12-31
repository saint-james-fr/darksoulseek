#!/usr/bin/env bash
# GitHub Actions gate (see check.yml). PRs: check-changed per side; push develop: full check + corpus.
set -euo pipefail
cd "$(dirname "$0")/.."

side="${1:-}"
if [[ "$side" != "rust" && "$side" != "web" ]]; then
  echo "usage: check-ci.sh rust|web" >&2
  exit 2
fi
export DSS_CHECK_SIDE="$side"

sides="$(scripts/check.sh sides)"
if [[ "${GITHUB_EVENT_NAME:-}" == "push" ]]; then
  scripts/check.sh all
else
  # The workspace's tests run on the push to develop (docs/agents/ci.md).
  DSS_CHECK_SKIP_NEXTEST=1 scripts/check.sh changed
fi

if [[ "$side" == "rust" && "$sides" == *"rust=true"* ]]; then
  cargo deny --log-level error check advisories
fi
if [[ "$side" == "rust" && "${GITHUB_EVENT_NAME:-}" == "push" ]]; then
  scripts/check-corpus.sh
fi
