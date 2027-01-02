#!/usr/bin/env bash
# One dev workflow, two faces: the desktop app, or the daemon with Vite in front. Both run on a store and folders
# that are the dev's to break. Nothing here points at the production store or the real library.
#
#   just dev-desktop [flags]   # Tauri app (debug): its own store, the bundled slskd
#   just dev-web     [flags]   # daemon on 6767, Vite HMR on 5180, slskd in Docker on 5030
#   just dev up      [flags]   # dev-web in the background, both services mocked (docs/agents/dev-stack.md)
#   just dev-reset   [mode]    # wipe .dev (or one mode's)
#
# A port that is taken moves to the next free one, so two worktrees can run side by side. PORT, VITE_PORT, SLSKD_PORT
# and SLSKD_WEB_PORT fix them.
#
# What stands behind the app (dev-web only):
#
#   --slskd docker     the pinned slskd in Docker (default); disconnected from Soulseek without a dev account
#   --slskd mock       web/e2e/mock-services.ts: peers that answer searches and send real audio files
#   --discogs real     api.discogs.com (default), with the token found in .dev.env, the production store or .env
#   --discogs mock     the same mock: 26 made-up records, no token, no network
#   --detach           return once everything answers; `just dev status` and `just dev down` take over
#
# Two axes. An unstated axis follows the store:
#
#   (nothing)          dev      dev      .dev/<mode>/, seeded once from the production store when there is one
#   --scratch-db       scratch  scratch  a temp folder for this run, removed on exit
#   --fresh-db         fresh    scratch  an empty store (migrated, no seed) for a real onboarding
#   --scratch-library  dev      scratch
#   --assets                            build web/dist too (the daemon's own page on 6767); otherwise
#                                       only when it is missing, since Vite serves the dev UI
#   --dry-run                           print what the two axes resolve to, and stop
#
# Downloads and filed files always land in the dev folders or a temp folder. The production store is read once,
# read-only, only to seed a copy on first run; it is never written.
#
# Soulseek: dev may use any account except the live one. Put DSS_DEV_SOULSEEK_USER and DSS_DEV_SOULSEEK_PASS in a
# gitignored .dev.env to use a dev account; without them slskd starts disconnected. The live account is refused, and
# a seeded dev store has its Soulseek username and password stripped.
#
# Every web run ends up signed in to Discogs and past the setup screen, except --fresh-db, which is for that screen.
set -euo pipefail
cd "$(dirname "$0")/.."
repo="$PWD"
# Inherited from some agent sandboxes: the binary would land in another checkout's cache, not where this looks.
unset CARGO_TARGET_DIR
args=("$@")
# The gitignored files with a token or a dev account exist in the main checkout only; a worktree reads them there.
main_repo="$(dirname "$(git rev-parse --path-format=absolute --git-common-dir)")"
env_file() { # <name>: this checkout's, or the main one's
    if [[ -f "$repo/$1" ]]; then printf '%s' "$repo/$1"; else printf '%s' "$main_repo/$1"; fi
}

# A gitignored .dev.env can hold DSS_DEV_SOULSEEK_USER/PASS (and any other dev-only setting). It is deliberately not
# exported: the values stay in this script instead of leaking into the daemon and the app.
if [[ -f "$(env_file .dev.env)" ]]; then
    # shellcheck source=/dev/null
    . "$(env_file .dev.env)"
fi

usage() {
    sed -n '2,/^set -euo pipefail$/p' "$0" | sed '$d' | sed 's/^# \{0,1\}//'
    exit 0
}

say() { printf '  %s\n' "$*"; }
die() {
    printf 'error: %s\n' "$*" >&2
    exit 1
}

run_pid() { python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["pid"])' "$1" 2>/dev/null || echo 0; }

reset() {
    local target="$repo/.dev"
    case "${1:-all}" in
    all) ;;
    desktop | web) target="$repo/.dev/$1" ;;
    *) die "reset takes desktop, web, or nothing (all)" ;;
    esac
    for run in "$repo"/.dev/run/*.json; do
        if [[ -f "$run" ]] && kill -0 "$(run_pid "$run")" 2>/dev/null; then
            die "a dev run is using .dev; stop it first (just dev down)"
        fi
    done
    if [[ ! -d "$target" ]]; then
        say "nothing to reset: $target does not exist"
        return 0
    fi
    rm -rf -- "$target"
    say "removed $target"
}

mode="${1:-}"
shift || true
case "$mode" in
reset) reset "$@" && exit 0 ;;
desktop | web) ;;
-h | --help | "") usage ;;
*) die "unknown mode '$mode' (desktop, web, reset)" ;;
esac

live="${DSS_LIVE_DATA:-$HOME/Library/Application Support/com.darksoulseek.rebuild}"
dev="$repo/.dev"
daemon="target/debug/darksoulseekd"
port_taken() { lsof -nP -iTCP:"$1" -sTCP:LISTEN >/dev/null 2>&1; }
free_port() { # <first>: it, or the next one nobody listens on
    local port="$1"
    while port_taken "$port"; do port=$((port + 1)); done
    printf '%s' "$port"
}
PORT="${PORT:-$(free_port 6767)}"
VITE_PORT="${VITE_PORT:-$(free_port 5180)}"
SLSKD_PORT="${SLSKD_PORT:-$(free_port 5030)}"
SLSKD_WEB_PORT="${SLSKD_WEB_PORT:-$(free_port 50300)}"
USERNAME="admin"
PASSWORD="admin-dev" # the daemon refuses fewer than 8 characters
# Named for this checkout and this run: cleanup can then tell a live sibling worktree's engine from an orphan.
source "$repo/scripts/dev-engines.sh"
container="$(engine_container_name "$repo" "$$")"
db=""
library=""
assets=""
dry_run=""
slskd=docker
discogs=real
mock_port=""
detach=""

flag_name() {
    case "$1:$2" in
    store:scratch) printf -- '--scratch-db' ;;
    store:fresh) printf -- '--fresh-db' ;;
    library:scratch) printf -- '--scratch-library' ;;
    esac
}

store_flag() {
    if [[ -n "$db" && "$db" != "$1" ]]; then
        die "$(flag_name store "$1") and $(flag_name store "$db") ask for different stores"
    fi
    db="$1"
}

library_flag() {
    if [[ -n "$library" && "$library" != "$1" ]]; then
        die "$(flag_name library "$1") and $(flag_name library "$library") ask for different libraries"
    fi
    library="$1"
}

while (($#)); do
    case "$1" in
    --scratch-db) store_flag scratch ;;
    --fresh-db) store_flag fresh ;;
    --scratch-library) library_flag scratch ;;
    --slskd | --discogs)
        case "$1:${2:-}" in
        --slskd:docker | --slskd:mock) slskd="$2" ;;
        --discogs:real | --discogs:mock) discogs="$2" ;;
        *) die "$1 takes $([[ "$1" == --slskd ]] && echo docker || echo real) or mock" ;;
        esac
        shift
        ;;
    --detach) detach=1 ;;
    --assets) assets=1 ;;
    --dry-run) dry_run=1 ;;
    -h | --help) usage ;;
    *) die "unknown flag '$1' (try --help)" ;;
    esac
    shift
done

if [[ "$mode" != web && ("$slskd$discogs" != dockerreal || -n "$detach") ]]; then
    die "--slskd, --discogs and --detach are for dev-web"
fi
# --fresh-db is for walking through the setup screen; every other run skips it.
onboard=1
[[ "$db" == fresh ]] && onboard=""
if [[ "$discogs" == mock ]]; then
    [[ "$db" != scratch ]] || die "--discogs mock starts from an empty store; drop --scratch-db"
    # Made-up records never mix with a store that has real ones.
    db=fresh
fi
db="${db:-dev}"
if [[ -z "$library" ]]; then
    case "$db" in
    scratch | fresh) library=scratch ;;
    *) library=dev ;;
    esac
fi

if [[ "$db" == scratch && ! -f "$live/app.db" ]]; then
    die "no production store at $live to copy (set DSS_LIVE_DATA, or use --fresh-db or --discogs mock)"
fi
if [[ -n "$assets" && "$mode" != web ]]; then
    die "--assets is for dev-web: the desktop serves its own UI"
fi

# A worktree has its own node_modules; fail before seeding or building rather than at the Vite/tauri exec.
need_web_bin() {
    [[ -x "web/node_modules/.bin/$1" ]] ||
        die "web/node_modules is missing; run \`yarn --cwd web install --frozen-lockfile\` here (each worktree installs its own)"
}
if [[ -z "$dry_run" ]]; then
    if [[ "$mode" == desktop ]]; then
        need_web_bin tauri
    else
        need_web_bin vite
    fi
fi

# One web run per checkout and name. The file says where everything is, and is there only while the run is ready.
run_file="$dev/run/${DSS_DEV_RUN:-web}.json"
run_log="${run_file%.json}.log"
vite_log="${run_file%.json}-vite.log"
if [[ "$mode" == web && -z "$dry_run" ]]; then
    if [[ -f "$run_file" ]] && kill -0 "$(run_pid "$run_file")" 2>/dev/null; then
        die "a dev run is already up in this checkout: just dev status, or just dev down"
    fi
    mkdir -p "$dev/run"
    rm -f "$run_file"
fi
if [[ -n "$detach" && -z "$dry_run" ]]; then
    for index in "${!args[@]}"; do
        [[ "${args[index]}" != --detach ]] || unset "args[index]"
    done
    # Its own session, so it outlives the shell, and the agent's tool call, that started it.
    DSS_DEV_LOG="$run_log" python3 -c 'import os, sys; os.setsid(); os.execvp(sys.argv[1], sys.argv[1:])' \
        "$repo/scripts/dev.sh" "${args[@]}" </dev/null >"$run_log" 2>&1 &
    child=$!
    until [[ -f "$run_file" ]]; do
        if ! kill -0 "$child" 2>/dev/null; then
            tail -n 40 "$run_log" >&2
            die "the dev stack did not start; the whole log is $run_log"
        fi
        sleep 0.3
    done
    disown "$child"
    exit 0
fi

# One folder for the run when either axis is throwaway: the store, the folders, or both live in it.
root=""
if [[ "$db" == scratch || "$db" == fresh || "$library" == scratch ]]; then
    tmp="${TMPDIR:-/tmp}"
    root="$(mktemp -d "${tmp%/}/darksoulseek-$mode.XXXXXX")"
fi
case "$db" in
dev) data="$dev/$mode/data" ;;
scratch | fresh) data="$root/data" ;;
esac
base=""
case "$library" in
dev) base="$dev/$mode" ;;
scratch) base="$root" ;;
esac
if [[ -n "$base" ]]; then
    library_dir="$base/library"
    downloads="$base/downloads"
    incomplete="$base/incomplete"
fi

# One writer for the folder settings, always on a store this run owns.
point_folders() {
    python3 - "$1" "$2" "$3" "$4" <<'PY'
import sqlite3, sys

db, library, downloads, incomplete = sys.argv[1:5]
with sqlite3.connect(db) as con:
    con.executemany(
        "INSERT OR REPLACE INTO settings (key, value) VALUES (?, ?)",
        [
            ("folders.library", library),
            ("folders.downloads", downloads),
            ("folders.incomplete", incomplete),
        ],
    )
PY
}

# The engine the web daemon talks to, and the two port numbers it would otherwise read from a live store.
point_engine() {
    python3 - "$1" "$2" <<'PY'
import sqlite3, sys

db, port = sys.argv[1:3]
with sqlite3.connect(db) as con:
    con.executemany(
        "INSERT OR REPLACE INTO settings (key, value) VALUES (?, ?)",
        [("engine.mode", "external"), ("engine.external_url", f"http://127.0.0.1:{port}")],
    )
PY
}

secret() {
    python3 - "$1" "$2" <<'PY'
import json, sys

path, key = sys.argv[1:3]
try:
    with open(path) as file:
        print(json.load(file).get(key, ""))
except FileNotFoundError:
    print("")
PY
}

# Writes a dev Soulseek account into the store and its secrets file, the two places both dev modes read.
write_soulseek_account() {
    python3 - "$1" "$2" "$3" "$4" <<'PY'
import json, os, sqlite3, sys, tempfile

db, secrets, username, password = sys.argv[1:5]
with sqlite3.connect(db) as con:
    con.execute(
        "INSERT OR REPLACE INTO settings (key, value) VALUES ('soulseek.username', ?)",
        (username,),
    )
try:
    with open(secrets) as file:
        data = json.load(file)
except FileNotFoundError:
    data = {}
data["soulseek-password"] = password
fd, path = tempfile.mkstemp(dir=os.path.dirname(secrets) or ".")
with os.fdopen(fd, "w") as file:
    json.dump(data, file)
os.chmod(path, 0o600)
os.replace(path, secrets)
PY
}

# Copies the live secrets a dev store still needs (Discogs, the external engine key) but never the Soulseek password.
copy_dev_secrets() {
    python3 - "$1" "$2" <<'PY'
import json, os, sys, tempfile

source, dest = sys.argv[1:3]
with open(source) as file:
    data = json.load(file)
data.pop("soulseek-password", None)
fd, path = tempfile.mkstemp(dir=os.path.dirname(dest) or ".")
with os.fdopen(fd, "w") as file:
    json.dump(data, file)
os.chmod(path, 0o600)
os.replace(path, dest)
PY
}

# Removes a live Soulseek account from a dev store, leaving every other secret alone.
scrub_soulseek_account() {
    python3 - "$1" "$2" <<'PY'
import json, os, sqlite3, sys, tempfile

db, secrets = sys.argv[1:3]
with sqlite3.connect(db) as con:
    con.execute("DELETE FROM settings WHERE key = 'soulseek.username'")
try:
    with open(secrets) as file:
        data = json.load(file)
except FileNotFoundError:
    data = {}
if "soulseek-password" in data:
    del data["soulseek-password"]
    fd, path = tempfile.mkstemp(dir=os.path.dirname(secrets) or ".")
    with os.fdopen(fd, "w") as file:
        json.dump(data, file)
    os.chmod(path, 0o600)
    os.replace(path, secrets)
PY
}

show_plan() {
    local store_note="" library_note=""
    case "$db" in
    dev) store_note="seeded from the production store on first run" ;;
    scratch) store_note="a per-run copy, removed on exit" ;;
    fresh) store_note="empty and migrated, removed on exit" ;;
    esac
    case "$library" in
    dev) library_note="your dev folders" ;;
    scratch) library_note="empty, removed on exit" ;;
    esac
    say "mode     $mode"
    say "store    $db ($store_note)"
    say "         $data"
    say "library  $library ($library_note)"
    say "         $library_dir"
    say "         downloads $downloads"
    say "         incomplete $incomplete"
    say "badge    DEV · store $db · library $library"
    if [[ "$mode" == web ]]; then
        say "ports    daemon $PORT · vite $VITE_PORT · slskd $SLSKD_PORT · slskd-web $SLSKD_WEB_PORT"
        say "slskd    $slskd"
        say "discogs  $discogs"
    fi
    if [[ -n "${soulseek_note:-}" ]]; then
        say "soulseek $soulseek_note"
    fi
}

# Read by `get_app_info`: the shell badges a dev run and names its store and library.
export DSS_DEV_STATUS="{\"mode\":\"$mode\",\"store\":\"$db\",\"library\":\"$library\"}"

if [[ -n "$dry_run" ]]; then
    show_plan
    [[ -n "$root" ]] && rm -rf "$root"
    exit 0
fi

if [[ -n "$base" ]]; then
    mkdir -p "$library_dir" "$downloads" "$incomplete"
fi

say "preparing the $mode dev set"
if [[ "$db" == fresh || ("$db" == dev && ! -f "$data/app.db" && ! -f "$live/app.db") ]]; then
    mkdir -p "$data"
    cargo build -q -p dss-daemon
    "$daemon" migrate --data-dir "$data" >/dev/null
    # The store is empty; the Discogs token and engine key are not. Soulseek is deliberately not copied: dev uses
    # its own account (DSS_DEV_SOULSEEK_USER/PASS) or starts disconnected.
    if [[ -f "$live/secrets.json" && "$discogs" == real ]]; then
        copy_dev_secrets "$live/secrets.json" "$data/secrets.json"
    fi
fi
if [[ "$db" == dev || "$db" == scratch ]]; then
    if [[ ! -f "$data/app.db" ]]; then
        mkdir -p "$data"
        say "seeding the store from $live"
        sqlite3 "$live/app.db" "VACUUM INTO '$data/app.db'"
        if [[ -f "$live/secrets.json" ]]; then
            copy_dev_secrets "$live/secrets.json" "$data/secrets.json"
        fi
    fi
fi
point_folders "$data/app.db" "$library_dir" "$downloads" "$incomplete"

# Dev may sign slskd in with any Soulseek account except the live one. One account cannot be signed in twice: the
# second login kicks the first, and slskd deliberately does not retry after a kick. This is the guard that keeps a
# local dev run from taking the deployed stack down (and vice versa).
live_account="$(sqlite3 -readonly "$live/app.db" "select value from settings where key='soulseek.username'" 2>/dev/null || true)"
live_password="$(secret "$live/secrets.json" soulseek-password)"
dev_account="${DSS_DEV_SOULSEEK_USER:-}"
dev_password="${DSS_DEV_SOULSEEK_PASS:-}"
soulseek_note=""
if [[ "$slskd" == mock ]]; then
    # Nobody signs in to anything: the account stays out of this run.
    dev_account=""
    dev_password=""
fi

if [[ -n "$dev_account" || -n "$dev_password" ]]; then
    [[ -n "$dev_account" && -n "$dev_password" ]] ||
        die "set both DSS_DEV_SOULSEEK_USER and DSS_DEV_SOULSEEK_PASS (or neither)"
    [[ "$dev_account" != "$live_account" ]] ||
        die "refusing to run dev as the live Soulseek account ($live_account); use any other account"
    [[ -z "$live_password" || "$dev_password" != "$live_password" ]] ||
        die "refusing to run dev with the live Soulseek password; use another account"
    write_soulseek_account "$data/app.db" "$data/secrets.json" "$dev_account" "$dev_password"
    soulseek_note="dev account $dev_account"
else
    dev_account="$(sqlite3 "$data/app.db" "select value from settings where key='soulseek.username'" 2>/dev/null || true)"
    dev_password="$(secret "$data/secrets.json" soulseek-password)"
    if [[ -n "$live_account" ]]; then
        if [[ "$dev_account" == "$live_account" ]] ||
            { [[ -n "$live_password" ]] && [[ "$dev_password" == "$live_password" ]]; }; then
            scrub_soulseek_account "$data/app.db" "$data/secrets.json"
            dev_account=""
            dev_password=""
            say "Soulseek: removed the live account from this dev store"
        fi
    fi
    if [[ -n "$dev_account" && -n "$dev_password" ]]; then
        soulseek_note="dev account $dev_account"
    else
        soulseek_note="none — engine starts disconnected (set DSS_DEV_SOULSEEK_USER/PASS in .dev.env)"
    fi
    [[ "$slskd" != mock ]] || soulseek_note="mock peers, nothing leaves this machine"
fi
say "Soulseek: $soulseek_note"
# The app refuses to save this account while a dev run is active: the deployed stack owns it.
export DSS_LIVE_SOULSEEK_USER="$live_account"

# Everything this run starts is stopped again, whichever mode it was: the web side's tasks, the container, and a
# scratch folder (KEEP=1 keeps it for debugging).
daemon_pid=""
vite_pid=""
mock_pid=""
stop_daemon() {
    [[ -n "$daemon_pid" ]] || return 0
    if kill -0 "$daemon_pid" 2>/dev/null; then
        kill -TERM "$daemon_pid" 2>/dev/null || true
        for _ in $(seq 1 60); do
            kill -0 "$daemon_pid" 2>/dev/null || break
            sleep 0.2
        done
        kill -KILL "$daemon_pid" 2>/dev/null || true
        wait "$daemon_pid" 2>/dev/null || true
    fi
    daemon_pid=""
}

cleanup() {
    local status=$?
    trap - EXIT INT TERM HUP
    if [[ -n "$vite_pid" ]] && kill -0 "$vite_pid" 2>/dev/null; then
        say "stopping the dev server"
        kill -TERM "$vite_pid" 2>/dev/null || true
        wait "$vite_pid" 2>/dev/null || true
    fi
    if [[ -n "$daemon_pid" ]]; then
        say "stopping the daemon"
        stop_daemon
    fi
    if [[ -n "$mock_pid" ]]; then
        kill "$mock_pid" 2>/dev/null || true
    fi
    if [[ "$mode" == web ]]; then
        rm -f "$run_file"
    fi
    if [[ "$mode:$slskd" == web:docker ]] && docker ps -a --format '{{.Names}}' | grep -qx "$container"; then
        say "removing the slskd container"
        docker rm -f "$container" >/dev/null 2>&1 || true
    fi
    if [[ -n "$root" ]]; then
        if [[ "${KEEP:-0}" == "1" ]]; then
            say "kept $root (KEEP=1)"
        else
            rm -rf "$root"
        fi
    fi
    # Ctrl-C (130) and TERM (143) are how a dev server is stopped, not a failure; a build that failed keeps its code.
    if ((status >= 128)); then
        status=0
    fi
    exit "$status"
}
trap cleanup EXIT INT TERM HUP

if [[ "$mode" == desktop ]]; then
    show_plan
    say "launching the app"
    DSS_DATA_DIR="$data" web/node_modules/.bin/tauri dev
    exit 0
fi

if [[ "$slskd" == docker ]]; then
    docker info >/dev/null 2>&1 || die "Docker is not running: start it, or use --slskd mock"
fi
# A run killed outright (SIGKILL cannot be trapped) leaves its container and temp folder behind. Only a container
# whose dev.sh PID is gone is removed: a sibling worktree's engine has a live PID and is left alone. A folder from
# a run younger than an hour is left alone, in case it is still in use.
if [[ "$slskd" == docker ]]; then
    say "cleaning up stale dev engines"
    reap_stale_engines
fi
tmp="${TMPDIR:-/tmp}"
for stale in "${tmp%/}"/darksoulseek-*; do
    if [[ -d "$stale" && "$stale" != "$root" ]]; then
        find "$stale" -maxdepth 0 -mmin +60 -exec rm -rf {} + 2>/dev/null || true
    fi
done
for port in "$PORT" "$VITE_PORT" "$SLSKD_PORT" "$SLSKD_WEB_PORT"; do
    if port_taken "$port"; then
        die "port $port is already taken; leave PORT, VITE_PORT, SLSKD_PORT and SLSKD_WEB_PORT unset to get free ones"
    fi
done

say "building the daemon"
cargo build -q -p dss-daemon
if [[ -n "$assets" ]]; then
    say "building the web bundle (served from the daemon on $PORT)"
    (cd web && yarn -s build >/dev/null)
fi

point_engine "$data/app.db" "$SLSKD_PORT"

# Every run, not only the first: this script signs in below, and a kept store may hold an older password.
say "setting the account ($USERNAME / $PASSWORD)"
printf '%s\n' "$PASSWORD" | "$daemon" passwd --data-dir "$data" --username "$USERNAME" >/dev/null

key="$(python3 -c 'import secrets; print(secrets.token_hex(16))')"

start_docker_slskd() {
    local engine_auth=()
    if [[ -n "$dev_account" && -n "$dev_password" ]]; then
        engine_auth=(-e SLSKD_SLSK_USERNAME="$dev_account" -e SLSKD_SLSK_PASSWORD="$dev_password")
        say "starting slskd with the dev Soulseek account ($dev_account)"
    else
        engine_auth=(-e SLSKD_FLAGS_NO_CONNECT=true)
        say "starting slskd disconnected: no dev Soulseek account"
    fi
    docker run -d --name "$container" \
        "${engine_auth[@]}" \
        -e SLSKD_API_KEY="$key" \
        -e SLSKD_DOWNLOADS_DIR=/downloads \
        -e SLSKD_INCOMPLETE_DIR=/incomplete \
        -p "127.0.0.1:$SLSKD_PORT:5030" -p "127.0.0.1:$SLSKD_WEB_PORT:50300" \
        -v "$data/slskd:/app" \
        -v "$downloads:/downloads" \
        -v "$incomplete:/incomplete" \
        "slskd/slskd:$(sed -n 's/^version="\(.*\)"$/\1/p' "$repo/scripts/fetch-slskd.sh")" >/dev/null
}

if [[ "$slskd" == mock || "$discogs" == mock ]]; then
    # One process for both. With a real slskd it still needs a port of its own for Discogs.
    mock_port="$SLSKD_PORT"
    [[ "$slskd" == mock ]] || mock_port="$(free_port $((SLSKD_PORT + 1)))"
    say "starting the mock services on $mock_port"
    MOCK_SLSKD_KEY="$key" node web/e2e/mock-services.ts --port "$mock_port" --downloads "$downloads" \
        --cache "$dev/mock-audio" --store "$data/app.db" &
    mock_pid=$!
    [[ "$discogs" != mock ]] || export DSS_DISCOGS_URL="http://127.0.0.1:$mock_port/discogs/"
fi
[[ "$slskd" == mock ]] || start_docker_slskd

say "waiting for slskd"
for _ in $(seq 1 60); do
    if curl -fsS -o /dev/null -H "X-API-Key: $key" "http://127.0.0.1:$SLSKD_PORT/api/v0/application" 2>/dev/null; then
        break
    fi
    sleep 1
done
curl -fsS -o /dev/null -H "X-API-Key: $key" "http://127.0.0.1:$SLSKD_PORT/api/v0/application" ||
    die "slskd did not answer on $SLSKD_PORT"

web_daemon_assets() {
    if [[ -n "$assets" ]]; then
        [[ -d web/dist ]] || die "run with --assets after yarn build in web/"
        printf '%s\n' web/dist
        return
    fi
    # The daemon requires --assets for its fallback route; web/dist there would be stale. A redirect nudges :6767 → Vite.
    local stub="$data/dev-web-assets"
    mkdir -p "$stub"
    cat >"$stub/index.html" <<EOF
<!doctype html>
<meta charset="utf-8">
<title>darksoulseek dev</title>
<meta http-equiv="refresh" content="0; url=http://127.0.0.1:$VITE_PORT/">
<p>Dev UI is on <a href="http://127.0.0.1:$VITE_PORT/">http://127.0.0.1:$VITE_PORT/</a> (Vite HMR).</p>
EOF
    printf '%s\n' "$stub"
}

start_daemon() {
    local asset_dir=()
    if [[ "$mode" == "web" ]]; then
        asset_dir=(--assets "$(web_daemon_assets)")
    elif [[ -n "$assets" && -d web/dist ]]; then
        asset_dir=(--assets web/dist)
    fi
    if ((${#asset_dir[@]})); then
        "$daemon" serve --data-dir "$data" --bind "127.0.0.1:$PORT" "${asset_dir[@]}" &
    else
        "$daemon" serve --data-dir "$data" --bind "127.0.0.1:$PORT" &
    fi
    daemon_pid=$!
    for _ in $(seq 1 60); do
        if curl -fsS -o /dev/null "http://127.0.0.1:$PORT/healthz" 2>/dev/null; then
            return 0
        fi
        sleep 0.5
    done
    printf 'the daemon did not answer on %s\n' "$PORT" >&2
    return 1
}

say "starting the daemon"
start_daemon || exit 1

cookie="$data/cookies"
curl -fsS -c "$cookie" -o /dev/null -X POST -H 'Content-Type: application/json' \
    -d "{\"username\":\"$USERNAME\",\"password\":\"$PASSWORD\"}" "http://127.0.0.1:$PORT/login"
curl -fsS -b "$cookie" -o /dev/null -X POST -H 'Content-Type: application/json' \
    -d "{\"url\":\"http://127.0.0.1:$SLSKD_PORT\",\"apiKey\":\"$key\"}" \
    "http://127.0.0.1:$PORT/api/use_external_engine" || die "the daemon refused the slskd key"
for _ in $(seq 1 40); do
    if curl -fsS -b "$cookie" -X POST "http://127.0.0.1:$PORT/api/get_engine_status" | grep -q '"ready":true'; then
        break
    fi
    sleep 0.5
done

# Where a Discogs token may already be, in the order they are tried. Printed as a request body, never on a command line.
discogs_body() {
    DSS_DEV_DISCOGS_TOKEN="${DSS_DEV_DISCOGS_TOKEN:-}" python3 - "$discogs" "$data/secrets.json" "$(env_file .env)" <<'PY'
import json, os, sys

mode, secrets, env = sys.argv[1:4]


def found():
    if mode == "mock":
        return "mock-token"
    if os.environ["DSS_DEV_DISCOGS_TOKEN"]:
        return os.environ["DSS_DEV_DISCOGS_TOKEN"]
    if os.path.exists(secrets):
        with open(secrets) as file:
            token = json.load(file).get("discogs-token")
        if token:
            return token
    if os.path.exists(env):
        with open(env) as file:
            for line in file:
                name, _, value = line.partition("=")
                if name.strip() == "DISCOGS_TOKEN":
                    return value.strip().strip("\"'")
    return ""


token = found()
if token:
    print(json.dumps({"token": token}))
PY
}
api() { # <command>, the body on stdin
    curl -sS -b "$cookie" -X POST -H 'Content-Type: application/json' -d @- "http://127.0.0.1:$PORT/api/$1"
}
if [[ -n "$onboard" ]] && printf '{}' | api get_settings | grep -q '"onboardingDone":false'; then
    body="$(discogs_body)"
    if [[ -z "$body" ]]; then
        say "WARNING: no Discogs token in .dev.env (DSS_DEV_DISCOGS_TOKEN), the production store or .env (DISCOGS_TOKEN):"
        say "         the app opens on its setup screen. --discogs mock needs none."
    else
        say "connecting Discogs ($discogs) and finishing the setup"
        printf '%s' "$body" | api connect_discogs | grep -q '"onboardingDone"' ||
            die "Discogs refused the token, or does not answer"
        printf '{}' | api finish_onboarding | grep -q '"onboardingDone":true' || die "the setup could not be finished"
    fi
    unset body
fi
rm -f "$cookie"

say "starting Vite with HMR on $VITE_PORT (API proxied to $PORT)"
export DSS_DAEMON_URL="http://127.0.0.1:$PORT"
# Vite's own lock allows one server per folder; each run has its ports and its cache, so they do not collide.
export DSS_VITE_CACHE="${run_file%.json}-vite"
(cd web && exec node_modules/.bin/vite --port "$VITE_PORT" --strictPort --bypass-lock) >"$vite_log" 2>&1 &
vite_pid=$!
for _ in $(seq 1 60); do
    if ! kill -0 "$vite_pid" 2>/dev/null || curl -fsS -o /dev/null "http://127.0.0.1:$VITE_PORT/" 2>/dev/null; then
        break
    fi
    sleep 0.5
done

printf '\n'
show_plan
printf '\n  UI       http://127.0.0.1:%s/  (Vite HMR — open this; :%s is API-only, not your latest Vue)\n' "$VITE_PORT" "$PORT"
printf '  login    %s / %s\n' "$USERNAME" "$PASSWORD"
printf '  engine   slskd (%s) on %s\n' "$slskd" "$SLSKD_PORT"
printf '\n  Rust changes rebuild and restart the daemon; Ctrl-C stops everything.\n\n'

curl -fsS -o /dev/null "http://127.0.0.1:$VITE_PORT/" || {
    tail -n 20 "$vite_log" >&2
    die "Vite did not answer on $VITE_PORT"
}
# Written last and in one move: this file is what says "ready".
python3 - "$run_file" <<PY
import json, os, sys

run = {
    "pid": $$,
    "ui": "http://127.0.0.1:$VITE_PORT",
    "daemon": "http://127.0.0.1:$PORT",
    "slskd": "$slskd",
    "slskdUrl": "http://127.0.0.1:$SLSKD_PORT",
    "discogs": "$discogs",
    "mockUrl": "http://127.0.0.1:$mock_port/mock" if "$mock_port" else None,
    "container": None if "$slskd" == "mock" else "$container",
    "username": "$USERNAME",
    "password": "$PASSWORD",
    "store": "$data/app.db",
    "library": "$library_dir",
    "downloads": "$downloads",
    "log": os.environ.get("DSS_DEV_LOG"),
    "viteLog": "$vite_log",
}
with open(sys.argv[1] + ".new", "w") as file:
    json.dump(run, file, indent=2)
os.replace(sys.argv[1] + ".new", sys.argv[1])
PY

# Poll the sources: no cargo-watch on every machine, and a second of latency is fine for a dev loop.
touch "$data/stamp"
while :; do
    if ! kill -0 "$daemon_pid" 2>/dev/null; then
        wait "$daemon_pid" 2>/dev/null || true
        daemon_pid=""
        cargo build -q -p dss-daemon || {
            sleep 2
            continue
        }
        start_daemon || true
        continue
    fi
    changed="$(find crates/daemon crates/api crates/core crates/runtime crates/domain crates/testkit Cargo.toml \
        -newer "$data/stamp" -name '*.rs' -o -newer "$data/stamp" -name 'Cargo.toml' 2>/dev/null | head -1)"
    if [[ -n "$changed" ]]; then
        say "Rust change, rebuilding the daemon ($changed)"
        stop_daemon
        cargo build -q -p dss-daemon || {
            sleep 2
            continue
        }
        start_daemon || true
    fi
    touch "$data/stamp"
    sleep 1
done
