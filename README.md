<p align="center">
  <a href="https://darksoulseek.maxencerobinet.fr/"><img src="docs/images/banner.webp" alt="Link Discogs to Soulseek. A sword in a blue fire, drawn with characters." width="100%"></a>
</p>

<h1 align="center">darksoulseek</h1>

<p align="center">
  <strong>Syncs your Discogs collection, searches Soulseek for missing tracks, names and files them.</strong><br>
  Free and open source. A desktop app for macOS and Windows, or a server you open in a browser.
</p>

<p align="center">
  <a href="https://darksoulseek.maxencerobinet.fr/demo/"><strong>Try the live demo</strong></a>
  &nbsp;·&nbsp; <a href="#install">Install</a>
  &nbsp;·&nbsp; <a href="https://darksoulseek.maxencerobinet.fr/docs.html">Docs</a>
  &nbsp;·&nbsp; <a href="https://darksoulseek.maxencerobinet.fr/">Website</a>
  &nbsp;·&nbsp; <a href="CONTRIBUTING.md">Contribute</a>
</p>

<p align="center">
  <a href="https://github.com/saint-james-fr/darksoulseek/actions/workflows/check.yml"><img src="https://github.com/saint-james-fr/darksoulseek/actions/workflows/check.yml/badge.svg?branch=develop" alt="Check"></a>
  <a href="https://github.com/saint-james-fr/darksoulseek/releases/latest"><img src="https://img.shields.io/github/v/release/saint-james-fr/darksoulseek?sort=semver&filter=v*" alt="Latest release"></a>
  <img src="https://img.shields.io/badge/desktop-macOS%20%7C%20Windows-2ea44f" alt="Desktop: macOS and Windows">
  <img src="https://img.shields.io/badge/server-linux%2Famd64-2496ED" alt="Server: linux/amd64">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="License: MIT"></a>
</p>

<p align="center">
  <a href="https://darksoulseek.maxencerobinet.fr/demo/">
    <picture>
      <source media="(prefers-reduced-motion: reduce)" srcset="site/public/img/screens/library.webp">
      <img src="docs/images/demo.webp" alt="A record is opened from the collection, its sources are compared track by track, and its eight tracks download until the record is complete." width="100%">
    </picture>
  </a>
</p>

<p align="center"><sub>One record, from missing to filed, sped up. This is the <a href="https://darksoulseek.maxencerobinet.fr/demo/">live demo</a>: the real interface on made-up records. Nothing is installed or downloaded.</sub></p>

## What it does

1. **Sync.** Your Discogs collection and wantlist arrive with their tracklists, covers, genres and styles. The connection
   is read-only: darksoulseek never writes to Discogs.
2. **Hunt.** Pick one track, one record or a whole slice of the collection. It searches Soulseek through
   [slskd](https://github.com/slskd/slskd) in the background and ranks what people share against the Discogs tracklist.
3. **Download.** It takes the best source your rules allow. When a source stalls, it retries or moves on to the next.
4. **File.** The album lands in `Artist - Album`, tagged from Discogs, with its cover.
5. **Maintain.** One scan compares the library with Discogs and lists what is off, so you can fix it in bulk.

## The right file, not just a file

Every file is held against the tracklist: its title, its length, its size and your quality floor.

<p align="center">
  <img src="docs/images/checks.webp" alt="Five files offered for one track. Four are refused: wrong track, wrong version, fake 320 and too low a quality. The FLAC that fits is taken." width="760">
</p>

- **Whole records first.** A folder with 8 of 8 tracks in MP3 320 ranks above a folder with 1 track in FLAC. If nobody has
  the whole record, the missing tracks come from somebody else.
- **It keeps looking.** Missing tracks are searched again after 15 minutes, then less and less often, up to once a week.
  **Search now** skips the wait.
- **You can overrule it.** A refusal in manual search shows its reason and a **Download anyway** button. A copy below your
  floor waits for you to say **Take anyway**. Automation never does either.

## Choose track by track

Open **Sources** on a record to see who has which track, and in which format. Here five tracks come as FLAC from one
person and three as MP3 from another. If the matcher misses, type your own search and link the find to a record.

<p align="center">
  <img src="site/public/img/screens/sources.webp" alt="The Sources pane: four people, a dot for each track they have, and the picked tracks circled." width="100%">
</p>

## Or leave it to Auto

Auto is off until you turn it on. Searching and downloading are two separate switches. Limit them by genre, style,
decade, letter or search text, and set the days and hours they may run. The wantlist is opt-in.

<p align="center">
  <img src="site/public/img/screens/auto.webp" alt="The Auto page: the main switch, the scope, the two stages, and the hours and days it may run." width="100%">
</p>

What needs a decision waits in **Needs you**, with the reason: a library that cannot take a finished download, sources
that disagree, an incomplete tracklist, a copy below your floor.

## Repair the library you already have

One scan finds wrong names and tags, missing and untracked files, orphan folders, extra copies and duplicates. Fix one row
or a whole batch. Every rename and delete goes into a log. If you import albums into another app and delete them here,
**Another app manages my albums** keeps them counted as yours.

```diff
  Hollow Parish - Vespers/
- Track01.flac
- 02_lauds_(vinyl rip).flac
- compline-FINAL.flac
+ Matins.flac
+ Lauds.flac
+ Compline.flac
```

<p align="center">
  <img src="site/public/img/screens/maintenance.webp" alt="The Maintenance page after a scan, with files to rename and tags to write." width="100%">
</p>

## On your computer, or on a server

The desktop app has everything in it. The server runs the same core on a machine that stays on, and you follow it from any
browser, phone included. Behind HTTPS it installs like an app.

<p align="center">
  <img src="docs/images/phones.webp" alt="The collection, a record and the Auto page at phone size." width="760">
</p>

## Install

### Desktop

Download the latest build from [Releases](https://github.com/saint-james-fr/darksoulseek/releases/latest).

| Platform                  | Asset                                          |
| ------------------------- | ---------------------------------------------- |
| macOS 11+ — Apple silicon | `.dmg` (`aarch64`)                             |
| macOS 11+ — Intel         | `.dmg` (`x64`)                                 |
| Windows 10/11 — x64       | NSIS `.exe` (per user) or `.msi` (per machine) |

The desktop bundles **slskd 0.26.2** and **FFmpeg 9.1**, so there is no separate Soulseek engine or media tool to
install. The server image includes FFmpeg too. You can also point the app at an existing slskd in
**Settings → Soulseek**.

Before the first launch:

- The builds are **unsigned**. On macOS, right-click the app → **Open** the first time (or
  `xattr -dr com.apple.quarantine /Applications/darksoulseek.app`). On Windows, SmartScreen may ask you to confirm:
  **More info → Run anyway**.
- There is **no auto-updater**: the app says when a new version is out, then you download it and replace the app.

### Server

`darksoulseekd` runs the same core without a window, serves the browser UI over HTTP, and is meant for a machine that
stays on.

- Container: `ghcr.io/saint-james-fr/darksoulseek` (linux/amd64), tagged with the release version or `:latest`.
- Tarballs: `darksoulseekd-linux-x64.tar.gz`, `darksoulseekd-macos-arm64.tar.gz`, `darksoulseekd-macos-x64.tar.gz`,
  `darksoulseekd-windows-x64.tar.gz`. They hold the program only, without the web interface: use the container, or build
  `web/` yourself and pass it with `--assets`.

The full guide — compose file, first-run account, folder layout, TLS, PWA install, backups, upgrades and rollback —
lives in [`deploy/README.md`](deploy/README.md). A coding agent can do the setup: the
[docs](https://darksoulseek.maxencerobinet.fr/docs.html#agent) have a prompt to paste. Two things are worth knowing up
front:

- The container starts with `--bootstrap-admin`, which creates `admin`/`admin` on an empty store. The app immediately
  asks you to replace that account; do it before exposing the port.
- The daemon has no TLS of its own. A password over cleartext HTTP is a compromised password: terminate TLS in front
  of it, and keep the published port on loopback.

### First run

The onboarding screen asks for your folders, your Discogs token and a Soulseek account, then starts a full Discogs
sync.

1. **Folders** — downloads, incomplete downloads, and the library root. The library is organized as
   `Artist - Album` inside that root. A fourth field, the **shared folder**, is optional.
2. **Discogs** — a personal access token, generated in Discogs under **Settings → Developers**. It stays in
   `secrets.json`, in the app's data folder.
3. **Soulseek** — on the desktop, a Soulseek username and password for the bundled engine. Give the app its own account:
   signing into the same account elsewhere disconnects one of the two clients. In a browser, the address and API key of
   your slskd instead.

Then forward **TCP 50300** on your router to the machine running slskd. Without it, peers cannot reach you, searches
return fewer results, and some transfers never start. **Settings → Connections** checks the port from outside.

### Sharing

darksoulseek shares nothing until you choose a folder. Some Soulseek users only let people who share download from
them. Set **Settings → Folders → Shared folder**: peers can then browse and download everything in that folder,
subfolders included. Clear the field to stop. With your own slskd, or on a server, sharing is set in slskd
(`SLSKD_SHARED_DIR`); the compose files take [one line in `.env`](deploy/README.md#sharing-with-soulseek).

## darksoulseek or Nicotine+?

[Nicotine+](https://nicotine-plus.org/) is a full Soulseek client. You search, browse people's folders, share your own,
join chat rooms and send messages. It runs on Linux, the BSDs, macOS and Windows. If you want to be on Soulseek, use it.

darksoulseek does a narrower job. It starts from your Discogs collection, checks what people offer against each
tracklist, downloads what is missing and files it. It has no chat and no folder browsing, and it shares only the
folder you choose (nothing by default).

## Soulseek, copyright and safety

Soulseek itself is legal, but most of what people share on it is copyrighted music. Downloading or sharing that
without permission is copyright infringement in most countries. darksoulseek automates the search and the filing. It
does not make a download lawful, so use your judgment. Buy the music you end up playing a lot, on Bandcamp or Beatport
for example: it supports the artists, and you get a clean, properly tagged file.

darksoulseek only downloads files with an audio extension, never an app or a zip claiming to be an album. If you also
use another Soulseek client, be wary of anything that isn't audio. As on any peer-to-peer network, the people you
connect with can see your IP address, and forwarding TCP 50300 lets them reach the engine on your machine. If you share a folder,
any peer can see the names of its files and download them.

## How it works

```mermaid
flowchart LR
  D[Discogs] -->|read-only sync| S[(SQLite store)]
  S --> H[Hunt and rank]
  H <-->|HTTP| K[slskd]
  K <--> P((Soulseek peers))
  H --> T[Transfers]
  T --> F[File and tag]
  F --> L[(Library)]
```

Each step is a durable job in one SQLite file, so a hunt, a transfer or a scan survives a restart and continues from the last
decision it saved. The core is Rust and the interface is Vue, the same one in the Tauri window and in the browser.
[`CONTRIBUTING.md`](CONTRIBUTING.md) has the modules and the design rules.

## Data, privacy and backups

darksoulseek is designed to keep your collection, your files and your credentials on your machine. The one
exception is a folder you choose to share on Soulseek.

- The desktop app itself answers only on `127.0.0.1`. The Soulseek engine also listens on TCP 50300, so that peers can
  reach it. The daemon serves a browser UI, but refuses a non-loopback bind
  unless `--insecure` names the risk, and the shipped container publishes only to loopback.
- Discogs tokens and Soulseek passwords live in `secrets.json` in the data folder, on the desktop and on a server. The
  file is plain text. On macOS and Linux only its owner can read it (mode `0600`); on Windows your user folder protects
  it. Treat a copy of the folder like a password. They are
  never sent to the browser.
- Outbound traffic is Discogs and Soulseek (through slskd), GitHub for the update check and ifconfig.co for the port
  check. There is no analytics service, no crash reporter and no backend account for the app itself.
- To back up a desktop install, copy its data folder while the app is closed. For the daemon, run
  `darksoulseekd backup --data-dir /data`; the snapshot is one folder with `app.db`, `secrets.json` and
  the sign-in account, taken consistently while the daemon writes. `darksoulseekd restore` puts one back.

App data lives in the platform app-data folder for `com.darksoulseek.rebuild` — on macOS,
`~/Library/Application Support/com.darksoulseek.rebuild/`, on Windows
`%APPDATA%\com.darksoulseek.rebuild\`. That folder holds `app.db`, `secrets.json` and logs; it is what to back up, and copying it while the app is closed is enough. The desktop and the server never share a live store: quit one before the other takes the folder over.

## Documentation

- [`CONTRIBUTING.md`](CONTRIBUTING.md) — setup, commands, tests, modules and house rules.
- [`llms.txt`](llms.txt) — links-first map of the project for AI assistants, also served at
  <https://darksoulseek.maxencerobinet.fr/llms.txt>.
- [`AGENTS.md`](AGENTS.md) — invariants, commands, layout and what not to touch. Written for AI agents and useful to
  anyone changing the core.
- [`GLOSSARY.md`](GLOSSARY.md) — the product language: release, track, hunt, source, pick, transfer, filing, surfaces.
- [`docs/design-system.md`](docs/design-system.md) — tokens, primitives and the rules the UI is held to.
- [`deploy/README.md`](deploy/README.md) — running the daemon, Docker, TLS, backups and upgrades.
- [`docs/agents/check-pipeline.md`](docs/agents/check-pipeline.md) — what each gate runs and when.
- [`docs/adr/`](docs/adr) — architecture decision records.

## Contributing

Issues and pull requests are welcome. If it gets one of your records wrong, open an issue and say which one. For anything
bigger than a fix, open an issue before the code. [`CONTRIBUTING.md`](CONTRIBUTING.md) has the setup, the tests and the
house rules.

## License

MIT — see [`LICENSE`](LICENSE). darksoulseek is not affiliated with Discogs or Soulseek.

Third-party components keep their own licenses. The desktop bundles slskd 0.26.2 and FFmpeg 9.1 as separate
executables; neither is linked into darksoulseek. FFmpeg is GPLv3, and its licence and source notice ship inside the
bundle, with the corresponding source tarball attached to each release.

## Acknowledgements

- [slskd](https://github.com/slskd/slskd) — the Soulseek engine the app drives.
- [Discogs](https://www.discogs.com/) — the collection, wantlist and release metadata.
- [Tauri](https://tauri.app/), [Rust](https://www.rust-lang.org/), [Vue](https://vuejs.org/) and
  [Tailwind CSS](https://tailwindcss.com/) — the stack this rewrite is built on.
- The Soulseek network and everyone who still shares their music.
