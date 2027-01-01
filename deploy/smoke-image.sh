#!/usr/bin/env bash
# The container smoke: the exact artifact people deploy, exercised the way they will.
#
# Builds the image (unless IMAGE names one), sets a password through `docker run`, serves it, logs in, opens the
# notice stream, restarts the container and checks the password survived. That last step is the one that catches a
# secret store that only lives in the process.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
image="${IMAGE:-darksoulseek:smoke}"
port="${PORT:-18080}"
volume="darksoulseek-smoke-data"
container="darksoulseek-smoke"
password="smoke-password-not-a-real-one"
# `passwd` without `--username` creates the `admin` account; `/login` wants both fields.
account="admin"
cookie="$(mktemp)"
events="$(mktemp)"

cleanup() {
    docker rm -f "$container" >/dev/null 2>&1 || true
    docker volume rm "$volume" >/dev/null 2>&1 || true
}
trap 'cleanup; rm -f "$cookie" "$events" "$events.head"' EXIT

say() { printf '  %s\n' "$*"; }

if [[ -z "${IMAGE:-}" ]]; then
    say "building $image (linux/amd64; runs under emulation on an arm64 host)"
    docker build -q --platform linux/amd64 -f "$here/deploy/Dockerfile" -t "$image" "$here" >/dev/null
fi

cleanup
docker volume create "$volume" >/dev/null

say "setting the password through the image's own CLI"
printf '%s\n' "$password" | docker run --rm -i --user 1000:1000 -v "$volume:/data" "$image" \
    passwd --data-dir /data >/dev/null

say "starting the daemon"
docker run -d --name "$container" --user 1000:1000 \
    -p "127.0.0.1:$port:6767" -v "$volume:/data" "$image" >/dev/null

say "waiting for health"
for _ in $(seq 1 60); do
    if docker exec "$container" darksoulseekd health --data-dir /data >/dev/null 2>&1; then
        break
    fi
    sleep 1
done
docker exec "$container" darksoulseekd health --data-dir /data >/dev/null

say "the SPA is served"
curl -fsS "http://127.0.0.1:$port/" | grep -qi '<!doctype html'

say "a command is refused without a session"
[[ "$(curl -s -o /dev/null -w '%{http_code}' -X POST "http://127.0.0.1:$port/api/get_settings")" == "401" ]]

say "the login is refused with the wrong password"
[[ "$(curl -s -o /dev/null -w '%{http_code}' -X POST -H 'Content-Type: application/json' \
    -d "{\"username\":\"$account\",\"password\":\"wrong\"}" "http://127.0.0.1:$port/login")" == "401" ]]

say "the login works"
[[ "$(curl -s -c "$cookie" -o /dev/null -w '%{http_code}' -X POST -H 'Content-Type: application/json' \
    -d "{\"username\":\"$account\",\"password\":\"$password\"}" "http://127.0.0.1:$port/login")" == "204" ]]
[[ "$(curl -s -b "$cookie" -o /dev/null -w '%{http_code}' -X POST "http://127.0.0.1:$port/api/get_settings")" == "200" ]]

say "the notice stream carries a change"
curl -sN -b "$cookie" --max-time 5 -D "$events.head" -o "$events" "http://127.0.0.1:$port/events" &
stream=$!
for _ in $(seq 1 20); do
    grep -qi '^content-type: text/event-stream' "$events.head" 2>/dev/null && break
    sleep 0.2
done
[[ "$(curl -s -b "$cookie" -o /dev/null -w '%{http_code}' -X POST "http://127.0.0.1:$port/api/disconnect_discogs")" == "200" ]]
wait "$stream" || true # curl ends on its own time limit
grep -q '"settings_changed"' "$events"

say "restarting the container"
docker restart "$container" >/dev/null
for _ in $(seq 1 60); do
    if docker exec "$container" darksoulseekd health --data-dir /data >/dev/null 2>&1; then
        break
    fi
    sleep 1
done

say "the session died with the process, the password did not"
[[ "$(curl -s -b "$cookie" -o /dev/null -w '%{http_code}' -X POST "http://127.0.0.1:$port/api/get_settings")" == "401" ]]
[[ "$(curl -s -c "$cookie" -o /dev/null -w '%{http_code}' -X POST -H 'Content-Type: application/json' \
    -d "{\"username\":\"$account\",\"password\":\"$password\"}" "http://127.0.0.1:$port/login")" == "204" ]]
[[ "$(curl -s -b "$cookie" -o /dev/null -w '%{http_code}' -X POST "http://127.0.0.1:$port/api/get_statistics")" == "200" ]]

say "one music folder: a finished song is renamed into the library, not copied"
docker run --rm --user 0 --entrypoint sh "$image" -ec \
    'cd /music && mkdir -p library slskd/downloads slskd/incomplete && touch /downloads/song
     ln /downloads/song /incomplete/song && ln /incomplete/song /library/song'

say "three music folders, as in compose files from before 2.6: each link leads to its own mount"
docker run --rm --user 0 --entrypoint sh -v /library -v /downloads -v /incomplete "$image" -ec \
    'for folder in library slskd/downloads slskd/incomplete; do grep -q " /music/$folder " /proc/mounts; done
     touch /library/song /downloads/song /incomplete/song'

say "slskd cannot reach the library"
for files in compose.yml "server/compose.yaml server/compose.one-folder.yaml"; do
    args=()
    for file in $files; do args+=(-f "$here/deploy/$file"); done
    SLSKD_USER=x SLSKD_PASS=x SLSKD_API_KEY=x SOULSEEK_IMAGE=x DSS_MUSIC_DIR=/m DSS_LIBRARY_DIR=/m/library \
        DSS_DATA_DIR=/x DSS_SLSKD_STATE_DIR=/x DSS_DOWNLOADS_DIR=/x DSS_INCOMPLETE_DIR=/x \
        docker compose --env-file /dev/null "${args[@]}" config --format json |
        python3 -c '
import json, sys
mounts = [v for v in json.load(sys.stdin)["services"]["slskd"]["volumes"] if v["target"].startswith("/music")]
assert [v["target"] for v in mounts] == ["/music/slskd"], mounts
assert mounts[0]["source"].endswith("/slskd"), mounts'
done

say "ok: login, SSE, restart survival and the music folders on $image"
