#!/bin/sh
# Leaves the `podstudio` command, which is the app itself, where the packages take it from.
# PODSTUDIO_COMMAND: one that's already built. `dev`: next to the window that Tauri will run.
set -eu
cd "$(dirname "$0")/.."
if [ "${1:-}" = dev ]; then
    cargo build -p podstudio-cli --target-dir target
    beside=${CARGO_TARGET_DIR:-apps/desktop/src-tauri/target}/debug/podstudio
    [ target/debug/podstudio -ef "$beside" ] || install -D target/debug/podstudio "$beside"
elif [ -n "${PODSTUDIO_COMMAND:-}" ]; then
    install -Dm755 "$PODSTUDIO_COMMAND" target/release/podstudio
else
    cargo build --release -p podstudio-cli --target-dir target
fi
