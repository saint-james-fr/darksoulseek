#!/usr/bin/env bash
# Waits for the release's Apple silicon smoke, and fails unless it passed, was not needed, or never got a machine.
#
# Asked of the API rather than through `needs`: a job GitHub found no machine for shows there as `cancelled` with no
# steps, but a publish job that needs it is skipped whatever its `if` accepts (2.3.x and 2.4.0).
#
# Run: scripts/await-arm64-smoke.sh <run-id> <attempt>   (GH_TOKEN, GH_REPO; any past run works as a check)
set -euo pipefail
run="${1:?run id}"
attempt="${2:?attempt}"

# The job times out by itself: 15 minutes for a machine, then 9 of steps. This is the backstop.
for _ in $(seq 1 120); do
    state="$(gh api "repos/{owner}/{repo}/actions/runs/$run/attempts/$attempt/jobs?per_page=100" --jq \
        '.jobs[] | select(.name == "smoke (macOS arm64)") | "\(.conclusion // "pending") \(.steps | length)"' || true)"
    case "$state" in
    "success "* | "skipped "*)
        echo "arm64 smoke: ${state% *}"
        exit 0
        ;;
    "cancelled 0")
        echo "::warning::no Apple silicon runner was available, so the arm64 app was built but not started"
        exit 0
        ;;
    "" | "pending "*) sleep 15 ;;
    *)
        echo "::error::the arm64 smoke ended as ${state% *}"
        exit 1
        ;;
    esac
done
echo "::error::the arm64 smoke did not finish"
exit 1
