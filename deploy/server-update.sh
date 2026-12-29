#!/usr/bin/env bash
# One-time auto-update wiring: script + systemd timer on the server.
#
# The timer pulls the image named by SOULSEEK_IMAGE in the site's .env and recreates the
# daemon when it changed. Point SOULSEEK_IMAGE at a moving tag to follow it, e.g.
#   just deploy-server --image ghcr.io/<owner>/darksoulseek:develop
# A one-off `just deploy-server --ref develop` builds a local tag instead, which the
# timer leaves alone (pull fails) until SOULSEEK_IMAGE names a registry tag again.
set -euo pipefail
cd "$(dirname "$0")/.."

if [[ -f .deploy.env ]]; then
    set -a
    # shellcheck source=/dev/null
    . ./.deploy.env
    set +a
fi

HOST="${DSS_HOST:?set DSS_HOST in .deploy.env or the environment}"
REMOTE_DIR="${DSS_REMOTE_DIR:-soulseekd}"

say() { printf '  %s\n' "$*"; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }

ssh -o BatchMode=yes "$HOST" true || die "cannot ssh to $HOST"
ssh -o BatchMode=yes "$HOST" "test -f ~/$REMOTE_DIR/.env" ||
    die "no ~/$REMOTE_DIR/.env on $HOST — copy deploy/server/.env.example and fill it"

SITE_DIR="$(ssh -o BatchMode=yes "$HOST" "readlink -f ~/$REMOTE_DIR")"
[[ "$SITE_DIR" == /* ]] || die "could not resolve ~/$REMOTE_DIR on $HOST"

say "installing the update script and units"
ssh -o BatchMode=yes "$HOST" "sudo install -m 755 ~/$REMOTE_DIR/soulseekd-update.sh /usr/local/bin/soulseekd-update"
ssh -o BatchMode=yes "$HOST" "cd ~/$REMOTE_DIR && sed -e 's|__SITE_DIR__|$SITE_DIR|g' soulseekd-update.service.template | sudo tee /etc/systemd/system/soulseekd-update.service >/dev/null"
ssh -o BatchMode=yes "$HOST" "sudo install -m 644 ~/$REMOTE_DIR/soulseekd-update.timer /etc/systemd/system/soulseekd-update.timer"
ssh -o BatchMode=yes "$HOST" 'sudo systemctl daemon-reload'

say "enabling the two-minute timer"
ssh -o BatchMode=yes "$HOST" 'sudo systemctl enable --now soulseekd-update.timer'

say "timers:"
ssh -o BatchMode=yes "$HOST" 'systemctl list-timers --all soulseekd-update.timer --no-pager || true'
