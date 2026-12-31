#!/bin/sh
# Puts each panel together in panels/dist/share, laid out like /usr/share or ~/.local/share.
set -eu
cd "$(dirname "$0")"
rm -rf dist
share=dist/share
gnome=$share/gnome-shell/extensions/podstudio@aleixbertranandreu.github.io
plasma=$share/plasma/plasmoids/io.github.aleixbertranandreu.podstudio
cinnamon=$share/cinnamon/applets/podstudio@aleixbertranandreu
omarchy=$share/podstudio/omarchy/aleixbertranandreu.podstudio
dms=$share/podstudio/dms/podStudio
icons=$share/icons/hicolor/scalable/status
mkdir -p "$share/podstudio" "$gnome" "$plasma" "$cinnamon" "$omarchy" "$dms" "$icons"

cp -R gnome/. icons "$gnome"
cp -R plasma/. "$plasma"
cp -R icons "$plasma/contents"
cp -R cinnamon/. icons "$cinnamon"
# One copy for all: PodStudio tells each panel where they are.
cp -R devices "$share/podstudio"
# For the bars that take icons by name, like Xfce's.
cp icons/*.svg "$icons"

# Bars made with Quickshell share theirs. They colour the icons themselves.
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
