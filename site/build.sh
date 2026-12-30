#!/usr/bin/env bash
# Builds the website into site/dist: the page, its pictures and the app's own demo.
set -euo pipefail
cd "$(dirname "$0")/.."
rm -rf site/dist
mkdir -p site/dist/devices
cp site/index.html site/style.css site/app.js site/install.sh site/og.png site/bud.webp site/tune.ogg site/tracks.json site/film.webp site/podstudio-3.webm site/podstudio-3.mp4 site/dist/
cp site/fonts/anybody.woff2 site/dist/
cp apps/desktop/src/assets/devices/*.webp site/dist/devices/
cp apps/desktop/public/assets/icon.png site/dist/icon.png
cd apps/desktop
npx vite build --base=./ --outDir ../../site/dist/demo --emptyOutDir
