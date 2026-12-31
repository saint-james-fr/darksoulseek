#!/usr/bin/env bash
# Runs deploy/server/soulseekd-update.sh against a stub docker: which runs recreate the daemon, and which fail.
set -euo pipefail
cd "$(dirname "$0")/.."

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir "$work/bin"
echo "SOULSEEK_IMAGE=registry/app:develop" >"$work/.env"
cat >"$work/bin/docker" <<'STUB'
#!/usr/bin/env bash
cd "$(dirname "$0")/.."
case "$*" in
"inspect --format {{.Image}} soulseekd") cat image ;;
"inspect --format {{.State.Status}}"*) cat state ;;
"image inspect"*) echo new ;;
"compose pull"*) exit "$(cat pull)" ;;
"compose up"*) echo new >image; echo up >>ups; [[ "$(cat state)" == "running healthy" ]] ;;
*) echo "unexpected: docker $*" >&2; exit 99 ;;
esac
STUB
chmod +x "$work/bin/docker"

# expect <what> <running image> <state> <pull exit> <wanted exit> <wanted recreations>
expect() {
  echo "$2" >"$work/image"; echo "$3" >"$work/state"; echo "$4" >"$work/pull"; : >"$work/ups"
  again "$1" "$5" "$6"
}
again() {
  local status=0
  PATH="$work/bin:$PATH" DSS_SITE_DIR="$work" bash deploy/server/soulseekd-update.sh >"$work/out" 2>&1 || status=$?
  if [[ "$status" -ne "$2" || "$(wc -l <"$work/ups" | tr -d ' ')" -ne "$3" ]]; then
    echo "server update: $1: exit $status (wanted $2), $(wc -l <"$work/ups") recreations (wanted $3)" >&2
    cat "$work/out" >&2
    exit 1
  fi
}

expect "a new image that comes up healthy" old "running healthy" 0 0 1
expect "a new image that never gets healthy" old "running unhealthy" 0 1 1
again "the next run after a failed rollout" 1 1
expect "the same image, crash-looping" new "restarting starting" 0 1 0
expect "the same image, healthy" new "running healthy" 0 0 0
expect "the same image, still starting" new "running starting" 0 0 0
expect "a daemon stopped on purpose" new "exited unhealthy" 0 0 0
expect "an image that cannot be pulled" old "running healthy" 1 0 0
echo "server update: 8 cases hold"
