# darksoulseek site

The public site: hand-written HTML, CSS and one ES module in `public/`, and the live demo at `/demo/`. `build.sh` puts
both in a folder: it fills in `{{VERSION}}` from the root `VERSION` and builds the demo.

```bash
npm ci && yarn --cwd ../web install   # Node 26
node --test rules.test.mjs            # the animations follow the app's own rules
./build.sh /tmp/site                  # the whole site, ready to serve
./deploy.sh                           # to Dokku app `darksoulseek` on tech1 (or $SITE_HOST)
node capture/covers.mjs               # ASCII sleeves for the made-up records
node capture/shots.mjs /tmp/site      # app screenshots, taken from the demo
node capture/readme.mjs /tmp/site     # the root README's banner, demo and pictures
```

The demo is the app's own Vue UI over a made-up world in `web/src/demo/`: `records.json` (the records), `world.ts` (hunts,
downloads and Auto, sped up), `library.ts` (Maintenance) and `commands.ts` (what each command answers). A new command in
the app needs an answer there; until it has one, the demo says it stops there. Work on it with `yarn --cwd ../web dev` at
`/demo.html` (without sleeves).

The records are invented. Redeploy after every release so the version, the download links and the demo follow: it is a step
of [release day](../docs/agents/ci.md#release-day).

## Between two releases

`develop` can hold features that nobody can download yet, and the demo would show them. To publish a correction, or to
retake the screenshots, build from the released tag with the site's files from `develop`:

```bash
git worktree add --detach ~/.worktrees/darksoulseek/site v<VERSION> && cd ~/.worktrees/darksoulseek/site
git checkout origin/develop -- site && yarn --cwd web install --frozen-lockfile
site/deploy.sh                        # or build.sh, then the capture scripts
```

The pages in `site/public/` therefore describe the latest release only.

`/stats` is GoatCounter (Dokku app `darksoulseek-stats`): no cookies, and it counts only on the production hostname.

`public/llms.txt` is the LLM-friendly index (canonical URLs, docs, source and deploy guide). Keep it in sync when a page
or major link moves. `build.sh` stamps `{{VERSION}}` and the deploy date (`{{DATE}}` in `sitemap.xml`).

Fonts: Jacquard 24 and IBM Plex Mono, both under the OFL (licences in `public/fonts/`).
