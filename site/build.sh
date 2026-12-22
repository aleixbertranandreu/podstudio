#!/usr/bin/env bash
# Builds the website into site/dist: the page, the README pictures and the app's own demo.
set -euo pipefail
cd "$(dirname "$0")/.."
rm -rf site/dist
mkdir -p site/dist/img
cp site/index.html site/og.png site/dist/
cp docs/readme/*.svg site/dist/img/
cp apps/desktop/public/assets/icon.png site/dist/icon.png
cd apps/desktop
cp node_modules/@fontsource-variable/inter/files/inter-latin-wght-normal.woff2 ../../site/dist/inter.woff2
npx vite build --base=./ --outDir ../../site/dist/demo --emptyOutDir
