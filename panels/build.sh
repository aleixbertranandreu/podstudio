#!/bin/sh
# Puts each panel together in panels/dist, ready to install or to upload to its store.
set -eu
cd "$(dirname "$0")"
rm -rf dist
gnome=dist/gnome/podstudio@aleixbertranandreu.github.io
mkdir -p "$gnome"
cp -R gnome/. icons "$gnome"
