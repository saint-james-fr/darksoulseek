#!/usr/bin/env bash
# The desktop's command list and the daemon's routes must name the same commands.
#
# Both are hand-maintained (collect_commands! and the commands! macro, plus the routes that need their own handler),
# so a command added to one and not the other compiles, ships, and is silently missing from a transport.
set -euo pipefail
cd "$(dirname "$0")/.."

# Signing in belongs to the daemon alone.
daemon_only='^(logout|change_credentials)$'

tauri="$(sed -n '/collect_commands!\[/,/^ *\]/p' src-tauri/src/ipc/mod.rs |
  grep -oE '[a-z_]+::[a-z_0-9]+' | sed 's/.*:://' | sort -u)" || {
  echo "no command found in collect_commands! (src-tauri/src/ipc/mod.rs)"
  exit 1
}
# A long `.route(` call is wrapped, so its name is looked for with the line breaks gone.
daemon="$(
  {
    sed -n '/^commands! {/,/^}/p' crates/daemon/src/http.rs | grep -oE '^    "[a-z_0-9]+"' | tr -d ' "'
    tr -d ' \n' <crates/daemon/src/http.rs | grep -oE '\.route\("/api/[a-z_0-9]+"' | sed 's/.*\///; s/"//' |
      grep -vE "$daemon_only"
  } | sort -u
)" || {
  echo "no route found in crates/daemon/src/http.rs, in commands! or in the router"
  exit 1
}

if ! diff <(echo "$tauri") <(echo "$daemon"); then
  echo "Commands above are missing from one side: < has no daemon route (crates/daemon/src/http.rs)," \
    "> is not in collect_commands! (src-tauri/src/ipc/mod.rs)."
  exit 1
fi
echo "✓ command routes match ($(echo "$tauri" | wc -l | tr -d ' ') commands, both transports)"
