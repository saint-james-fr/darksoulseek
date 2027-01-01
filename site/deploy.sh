#!/usr/bin/env bash
# Publishes site/ to the Dokku app `darksoulseek` on tech1. The release number comes from the root VERSION file and the
# demo from web/, so both must be those of the latest GitHub release: it refuses anything else (README.md says how).
#   SITE_HOST=user@host site/deploy.sh   to publish somewhere else
set -euo pipefail
cd "$(dirname "$0")"

host="${SITE_HOST:-tech1}"
version="$(tr -d '[:space:]' < ../VERSION)"
latest="$(curl -fsSL -o /dev/null -w '%{url_effective}' https://github.com/saint-james-fr/darksoulseek/releases/latest)"
if [[ "${latest##*/}" != "v$version" ]]; then
  echo "VERSION is $version, but the latest release is ${latest##*/}" >&2
  exit 1
fi
if ! git diff --quiet "v$version" -- ../web ../VERSION; then
  echo "web/ is not the one of v$version, so the demo would show what nobody can download" >&2
  exit 1
fi

build="$(mktemp -d)"
trap 'rm -rf "$build"' EXIT

./build.sh "$build/public"
cp nginx.conf Dockerfile "$build/"

COPYFILE_DISABLE=1 tar --no-xattrs -C "$build" -cf - . |
  ssh "$host" "sudo dokku git:from-archive --archive-type tar darksoulseek --"

if [[ -z "${SITE_HOST:-}" ]]; then
  curl -fsS --retry 5 --retry-all-errors https://darksoulseek.maxencerobinet.fr/docs.html | grep "covers version $version" >/dev/null ||
    { echo "the live site does not show $version" >&2; exit 1; }
  echo "the live site shows $version"
fi
