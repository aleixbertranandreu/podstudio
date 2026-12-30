#!/bin/sh
# Puts each panel together in panels/dist, ready to install or to upload to its store.
set -eu
cd "$(dirname "$0")"
rm -rf dist
gnome=dist/gnome/podstudio@aleixbertranandreu.github.io
mkdir -p "$gnome"
cp -R gnome/. icons "$gnome"

plasma=dist/plasma/io.github.aleixbertranandreu.podstudio
mkdir -p "$plasma"
cp -R plasma/. "$plasma"
cp -R icons "$plasma/contents"

cinnamon=dist/cinnamon/podstudio@aleixbertranandreu
mkdir -p "$cinnamon"
cp -R cinnamon/. icons "$cinnamon"

# Bars made with Quickshell share theirs. They colour the icons themselves.
omarchy=dist/omarchy/aleixbertranandreu.podstudio
dms=dist/dms/podStudio
mkdir -p "$omarchy" "$dms"
{
    echo ".pragma library"
    echo "const paths = {"
    for icon in icons/*.svg; do
        name=${icon#icons/podstudio-}
        printf '    "%s": "%s",\n' "${name%-symbolic.svg}" "$(sed -n 's/.* d="\([^"]*\)".*/\1/p' "$icon")"
    done
    echo "};"
} > dist/Icons.js
cp omarchy/* quickshell/* dist/Icons.js "$omarchy"
cp dms/* quickshell/* dist/Icons.js "$dms"
rm dist/Icons.js
