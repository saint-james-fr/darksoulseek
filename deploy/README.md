# Running Dark Soulseek as a daemon

This folder holds everything for the **headless container**: `Dockerfile`, `compose.yml`, `smoke-image.sh`,
`test-contract.sh`, `.env.example`. Image build context is the **repo root** (`docker build -f deploy/Dockerfile .`;
`just smoke-image` does that). `.dockerignore` at the repo root applies to that context.

One process owns the store, runs the same loops as the desktop app and answers HTTP. It is the *server* posture: a
machine that stays on, reached from a browser. The Tauri app is the *desktop* posture, and the two never connect —
the desktop always owns its own data folder and talks to its own process. Running both on one machine is not
supported: two data folders are two libraries.

Each posture locks its data folder while it runs (`posture.lock`) and writes a `posture` marker naming itself. The
other refuses a folder that is **in use** right now and takes it over once it is free, so quitting one app is enough
to let the other use the same store; the marker only says which app ran last.

```
./config                  →  /data        app.db, secrets.json, daemon.json, password, logs, backups   (local disk only)
./music/library           →  /library     the tagged library
./music/slskd/downloads   →  /downloads   finished downloads, shared with slskd
./music/slskd/incomplete  →  /incomplete  slskd's partial files, shared with slskd
./slskd                   →  /app         slskd's own state
```

**The rule that cannot be checked from inside:** the daemon and slskd must see the same host folder as the downloads
folder. slskd writes there; the daemon looks there and moves the file into `/library/…`. Two different folders break
filing silently.

### One folder for the music

`./music` is one mount, at `/music`; in the daemon's image `/library`, `/downloads` and `/incomplete` are links into it.
Moving a file inside one mount is a rename. Between two mounts it is a full copy, even on the same disk, and a song
moves three times between slskd and the library. slskd talks to strangers, so it gets `./music/slskd` only: it cannot
write to the library.

Compose files from before 2.6 mount the three folders one by one. They keep working, at that price. To change, take the
new `compose.yml`, then:

```sh
docker compose down
mkdir -p music/slskd && chown 1000:1000 music music/slskd
mv library music/ && mv downloads incomplete music/slskd/
docker compose up -d
```

If `SHARE_DIR` in `.env` is `./library`, it becomes `./music/library`. Nothing changes in the app's settings: the paths
it stores stay `/library`, `/downloads` and `/incomplete`. An image older than 2.6 cannot use the new layout, so going
back to one means going back to the three mounts too.

On the managed deployment the same is `DSS_MUSIC_DIR` and `COMPOSE_FILE` in the target's `.env` (see
[`server/.env.example`](server/.env.example)): the host folder must hold `library`, `slskd/downloads` and
`slskd/incomplete` under those names. Leave both lines out when the folders are on different disks.

## First run

1. Copy `compose.yml` and `.env.example` (rename to `.env`) to the host, next to the folders above:
   ```sh
   mkdir -p config music/library music/slskd/downloads music/slskd/incomplete slskd
   # the uid:gid the containers run as must own all of them
   chown -R 1000:1000 config music slskd
   printf 'SLSKD_USER=...\nSLSKD_PASS=...\nSLSKD_API_KEY=%s\n' "$(openssl rand -hex 24)" > .env
   ```
2. In `compose.yml`, set `image:` to `ghcr.io/saint-james-fr/darksoulseek:<version>`, with the version you want from
   [Releases](https://github.com/saint-james-fr/darksoulseek/releases). To build it yourself instead, run
   `docker compose build` from `deploy/` in a clone of the repository.
3. `docker compose up -d`; both services start. The daemon is started with `--bootstrap-admin`: when the store has no
   account it creates **`admin`/`admin`**, so the first browser can reach it. Do not leave that pair in place.
   On the first sign-in the app replaces itself with **Set up your account** — choose your username and password
   there. Until you do, every API except the setup commands is refused, so a default deployment cannot be used by
   someone who skips the screen.
   If you would rather never expose the default, create the account before the port is published instead:
   ```sh
   docker compose run --rm darksoulseek passwd --data-dir /data --username <name>
   ```
   It waits without a prompt: type the password (at least 8 characters, visible on screen) and press Enter. Then sign in
   as usual. Change credentials later in **Settings → Profile** (current
   password required; every other session is signed out).
4. Open `http://127.0.0.1:6767` (or the host's URL), sign in (or `admin`/`admin` on a brand-new store), and finish
   onboarding **with the container paths**: folders `/library`, `/downloads`, `/incomplete`; the Discogs token; the
   slskd URL `http://slskd:5030` and the `SLSKD_API_KEY` from `.env`.
5. Forward TCP 50300 on the router to this host. Until that is open, searches return fewer results and some
   transfers never start.

## Sharing with Soulseek

Nothing is shared until you name a folder. Add it to `.env` and recreate slskd:

```sh
echo 'SHARE_DIR=./music/library' >> .env
docker compose up -d slskd
```

Peers can browse and download everything in that folder, subfolders included. It is mounted read-only at `/shared`, and
uid 1000 must be able to read it. Remove the line and run the same command to stop. The managed deployment below uses
`DSS_SHARE_DIR` in the target's `.env`. The shared folder is slskd's setting, so the app's Settings page does not set
it on a server. With a compose file from an earlier release, take the new one first.

## Install as an app (PWA)

The web UI ships a manifest, icons and a service worker. Install it from an **HTTPS** origin (the tailnet URL or
`localhost`); a plain-HTTP `*.local` name is not a secure context, so the service worker is deliberately skipped
there and the browser will not offer installation. Chrome/Edge: install from the address bar; iOS Safari: Share →
Add to Home Screen. The shell is cached for offline display, but API calls and the SSE stream always go to the daemon.

## TLS and the network

The daemon has no TLS of its own: a password over cleartext HTTP is a compromised password. The published port is
loopback-only, so a deployment on the LAN needs a proxy (Traefik, Caddy, nginx) terminating TLS in front of it.

- Bind the daemon to `127.0.0.1` and let the proxy reach it, or keep `--insecure` (the container's default, needed for
  the compose network) and publish only to loopback.
- When the proxy is on the compose network, give the daemon its subnet so the session cookie is marked `Secure`:
  ```yaml
  - --trust-proxy-cidr
  - 172.16.0.0/12
  ```
  Without a trusted network the `X-Forwarded-Proto` header is ignored, whoever sends it.
- Five wrong passwords lock an address out for five minutes. The same flag makes the daemon read the real address from
  the proxy's `X-Forwarded-For`; without it, everyone behind the proxy counts as one address and is locked out
  together. Do the same when the proxy runs on the host itself: the daemon then sees Docker's address.

## Backups

The backup set is `./config`. A snapshot is one folder holding the database, the secrets and the account. It does not
hold your music, `.env` or slskd's folder, and old snapshots are never deleted: copy them to another disk.

```sh
docker exec darksoulseek darksoulseekd backup --data-dir /data
# → /data/backups/backup-<seconds>/{app.db,secrets.json,password}
```

`SQLite`'s own `VACUUM INTO` reads a consistent copy while the daemon writes, so a timer needs no downtime. The
daemon also takes one automatically when the store's schema is older than the binary — the one upgrade step pulling
an older image cannot undo.

**Restore:** stop the daemon, put the snapshot back with the image's own command, start it again. `docker compose run`
uses the service's folders and user, so the snapshot's path is the one inside the container:

```sh
docker compose stop darksoulseek
docker compose run --rm darksoulseek restore /data/backups/<snapshot> --data-dir /data
docker compose up -d darksoulseek
```

On the managed deployment the service is called `soulseekd`: run the same three commands with that name, from
`~/soulseekd` on the target, and stop `soulseekd-update.timer` first (`sudo systemctl stop soulseekd-update.timer`) so it
does not start the daemon half way.

Do not copy `app.db` by hand. SQLite keeps recent writes in `app.db-wal` beside it, and a journal left next to another
database damages it or brings back what you wanted to undo. `restore` checks the snapshot first, refuses to run while a
daemon uses the folder, and keeps everything it replaces in `/data/backups/replaced-<seconds>/`, which you can restore
the same way. A snapshot taken by an older release has no `password` file: the account already there is kept.

## Upgrades and rollback

Change the version in `image:` first. A release can also change the rest of `compose.yml`, which sets the slskd version
too, so compare yours with the new one. Then:

```sh
docker compose pull && docker compose up -d
```

Migrations run at open, after the automatic pre-migration backup. A newer schema refuses to open under an older binary
rather than corrupting it, so going back takes both steps, in this order:

1. Restore `/data/backups/pre-migration-v<n>-<seconds>` as above, with the image you have now, but do not start it.
2. Set `image:` (or `SOULSEEK_IMAGE`) to the previous version, then `docker compose up -d`.

When the upgrade made no `pre-migration` folder, the format did not change: step 2 is enough.

Copies of `compose.yml` made before slskd ran as uid 1000 leave root-owned files behind. When you take the new copy, stop
slskd and run the `chown` of [First run](#first-run) once more, or slskd cannot write its own folder.

## Logs

`docker logs darksoulseek` is the live stream; the daemon also keeps `/data/darksoulseek.<date>.log` (daily
rotation, seven kept), which is in `./config` on the host. Share only those files:
the same folder holds your secrets. Both are bounded: the compose file sets the engine's `json-file` rotation, the file
rotates itself from the data folder.

## CLI, from the host

```sh
docker exec darksoulseek darksoulseekd status --data-dir /data    # counts, read-only
docker exec darksoulseek darksoulseekd doctor --data-dir /data    # integrity checks, non-zero on failure
docker exec darksoulseek darksoulseekd health --data-dir /data    # is it answering; the healthcheck's own command
docker exec darksoulseek darksoulseekd backup --data-dir /data    # a snapshot now
```

`restore` is the one command that needs the daemon stopped: see [Backups](#backups).

## When it does not work

- **`EACCES` on the first write** — the uid the container runs as does not own the mounted folder. `chown` it (see
  first run), or set `user:` in `compose.yml` to the owner.
- **"The account on this server cannot be read"** — `config/password` is damaged or belongs to another user. Nobody can
  sign in until you set the account again: `docker compose run --rm darksoulseek passwd --data-dir /data --username
  <name>`, then type the password.
- **Login loops back** — the cookie is `HttpOnly` and `SameSite=Strict`; behind a proxy, the browser must reach the
  daemon on the same origin it logs in to.
- **Engine never turns ready** — the slskd URL is `http://slskd:5030` on the compose network and the API key must
  match `SLSKD_API_KEY`.
- **Searches find little or nothing** — TCP 50300 is probably not forwarded.

## Managed server deployment (`deploy/server/`)

A second, fuller deployment path for a machine that stays on: the image is built on the **development machine**
(`linux/amd64`, cross-compiled) and streamed with `docker save | gzip | ssh docker load`; the server never builds.
Every machine-specific value (paths, port, LAN name, Tailscale Service) lives only in the target's
`~/soulseekd/.env`, copied from [`server/.env.example`](server/.env.example) and chmod 600. The repository carries
no host names, IPs, tailnet names or bucket names.

| Item | Value |
|---|---|
| App dir on the target | `~/soulseekd` (`compose.yaml`, `.env` 0600) |
| Config / DB | `DSS_DATA_DIR` → `/data` |
| slskd state | `DSS_SLSKD_STATE_DIR` → `/app` |
| Library | `DSS_LIBRARY_DIR` → `/library` |
| Downloads / incomplete | `DSS_DOWNLOADS_DIR`, `DSS_INCOMPLETE_DIR` |
| The three on one disk | `DSS_MUSIC_DIR` → `/music`. The three above stay in `.env` too |
| Shared with Soulseek (optional) | `DSS_SHARE_DIR` → `/shared`, read-only |
| Loopback | `127.0.0.1:${DSS_PORT:-8088}` |
| LAN | `http://${DSS_SERVER_NAME}/` (nginx template + mDNS) |
| Tailnet | `https://${DSS_TAILNET_HOST}/` (`svc:` Service) |

Local values: create `.deploy.env` at the repo root (gitignored) with `DSS_HOST=<ssh target>`, optionally
`DSS_REMOTE_DIR` (default `soulseekd`) and `DSS_LIVE_DATA` (the desktop store to migrate). The target's `.env` is the
only place its paths/names live.

First run, in order:

```sh
# 1. On the target: copy deploy/server/.env.example to ~/soulseekd/.env, fill DSS_* and the Soulseek keys, chmod 600,
#    create the five host directories and chown them to 1000:1000.
just deploy-server-seed     # only when migrating an existing desktop store
just deploy-server          # build here, stream the image, compose up (loopback only)
just deploy-server-host     # render/install nginx + mDNS + Tailscale Service from the target .env
just deploy-server-update   # two-minute timer that pulls SOULSEEK_IMAGE and recreates on change
```

Every later deploy is `just deploy-server` (or `--ref <branch|tag|sha>`, or `--image <ref>`). Local images are
tagged `soulseekd:local` and `soulseekd:local-<sha>`; neither deploy path runs `just check`.

**Following develop:** CI builds the server image after every green `Check` on `develop` and pushes it as
`ghcr.io/saint-james-fr/darksoulseek:develop` (plus `:develop-<sha>`). A host wired with `just deploy-server-update`
runs a two-minute timer that pulls whatever tag `SOULSEEK_IMAGE` names and recreates the daemon only when the image
changed. Point `.env` at that tag once (`just deploy-server --image ghcr.io/saint-james-fr/darksoulseek:develop`) and
every merged PR lands on the host within a few minutes. A manual `just deploy-server --ref ...` pins a local image tag
again, which the timer leaves alone until `SOULSEEK_IMAGE` names a registry tag.
A daemon that is unhealthy or keeps restarting fails the timer's unit on every run, so a bad rollout stays in
`systemctl --failed` until it is fixed. The timer does not roll back by itself.

**Credentials:** a fresh store is started with `--bootstrap-admin`, so the first sign-in is **admin/admin** (only
when no account exists). The browser then shows **Set up your account** and the daemon refuses every API command
except the setup ones until you choose your own username and password. Change them later in
**Settings → Profile**.

**Install as an app:** the manifest/service worker need a secure context. Use the HTTPS tailnet URL (or localhost);
a plain-HTTP LAN name is deliberately not registered.
