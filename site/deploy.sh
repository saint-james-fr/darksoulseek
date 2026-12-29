#!/usr/bin/env bash
# Publishes site/ to the Dokku app `darksoulseek` on tech1. The release number comes from the root VERSION file, so run
# it once the GitHub release for that version exists: the download links point at it.
#   SITE_HOST=user@host site/deploy.sh   to publish somewhere else
set -euo pipefail
cd "$(dirname "$0")"

host="${SITE_HOST:-tech1}"
build="$(mktemp -d)"
trap 'rm -rf "$build"' EXIT

./build.sh "$build/public"
cp nginx.conf Dockerfile "$build/"

COPYFILE_DISABLE=1 tar --no-xattrs -C "$build" -cf - . |
  ssh "$host" "sudo dokku git:from-archive --archive-type tar darksoulseek --"
