#!/usr/bin/env bash
# Puts the whole site in a folder, ready to serve: the pages with the release number in place, and the demo built from
# web/. Needs `yarn --cwd web install`.
#   site/build.sh <folder>
set -euo pipefail
out="$(mkdir -p "$1" && cd "$1" && pwd)"
cd "$(dirname "$0")"

version="$(tr -d '[:space:]' < ../VERSION)"
today="$(date -u +%F)"
cp -R public/. "$out/"
sed -i.bak "s/{{VERSION}}/$version/g" "$out"/*.html
sed -i.bak "s/{{DATE}}/$today/g" "$out"/sitemap.xml
rm "$out"/*.bak
if grep -q '{{' "$out"/*.html "$out"/sitemap.xml; then echo "a placeholder is left in the pages" >&2; exit 1; fi

(cd ../web && node_modules/.bin/vite build --config vite.demo.config.ts --logLevel warn)
mkdir -p "$out/demo/covers"
cp -R ../web/dist/demo/assets ../web/dist/demo/logo.png "$out/demo/"
cp ../web/dist/demo/demo.html "$out/demo/index.html"
cp capture/covers/*.webp "$out/demo/covers/"
