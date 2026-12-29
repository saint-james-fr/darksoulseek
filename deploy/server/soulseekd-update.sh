#!/usr/bin/env bash
# soulseekd-update — follow the image tag named in the site's .env.
#
# Installed to /usr/local/bin/soulseekd-update by deploy/server-update.sh and run by
# soulseekd-update.timer as root. Pulls SOULSEEK_IMAGE, compares the pulled image with the
# running container's image and recreates the daemon only when it changed. A local-only
# tag (from `just deploy-server --ref ...`) fails the pull and is left alone; point
# SOULSEEK_IMAGE at a registry tag (e.g. ghcr.io/<owner>/darksoulseek:develop) to opt in.
set -euo pipefail

site="${DSS_SITE_DIR:?set DSS_SITE_DIR (deploy/server-update.sh renders it into the unit)}"
cd "$site"

image="$(sed -n 's/^SOULSEEK_IMAGE=//p' .env | head -1)"
[[ -n "$image" ]] || { echo "SOULSEEK_IMAGE is empty in $site/.env" >&2; exit 1; }

running="$(docker inspect --format '{{.Image}}' soulseekd 2>/dev/null || true)"

if ! docker compose pull --quiet soulseekd; then
    echo "soulseekd-update: could not pull $image; keeping the running container"
    exit 0
fi

pulled="$(docker image inspect --format '{{.Id}}' "$image")"
if [[ "$pulled" == "$running" ]]; then
    exit 0
fi

echo "soulseekd-update: $image changed, recreating soulseekd"
docker compose up -d --no-deps --wait --wait-timeout 120 soulseekd
