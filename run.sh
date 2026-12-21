#!/usr/bin/env bash
set -euo pipefail

# Resolve real directory even when invoked through ~/.local/bin/podstudio symlink
SCRIPT_PATH="$(readlink -f "${BASH_SOURCE[0]}")"
SCRIPT_DIR="$(cd "$(dirname "$SCRIPT_PATH")" && pwd)"

# Auto-detect libgtk4-layer-shell across Fedora, Arch, Debian/Ubuntu, openSUSE, ARM64.
# On GNOME, KDE, or X11 (where layer-shell is absent/unsupported), PodStudio gracefully
# falls back to a standard floating GTK4 window with zero LD_PRELOAD errors.
if [ -n "${WAYLAND_DISPLAY:-}" ] && [ "${XDG_CURRENT_DESKTOP:-}" != "GNOME" ]; then
    LAYER_LIB=""
    for candidate in \
        /usr/lib64/libgtk4-layer-shell.so.0 \
        /usr/lib/libgtk4-layer-shell.so.0 \
        /usr/lib/x86_64-linux-gnu/libgtk4-layer-shell.so.0 \
        /usr/lib/aarch64-linux-gnu/libgtk4-layer-shell.so.0 \
        /usr/local/lib/libgtk4-layer-shell.so.0; do
        if [ -r "$candidate" ]; then
            LAYER_LIB="$candidate"
            break
        fi
    done

    if [ -z "$LAYER_LIB" ] && command -v ldconfig >/dev/null 2>&1; then
        LAYER_LIB="$(ldconfig -p 2>/dev/null | awk '/libgtk4-layer-shell\.so\.0/{print $NF; exit}')"
    fi

    if [ -n "$LAYER_LIB" ] && [ -r "$LAYER_LIB" ]; then
        export LD_PRELOAD="${LAYER_LIB}${LD_PRELOAD:+:$LD_PRELOAD}"
    fi
fi

exec python3 "${SCRIPT_DIR}/app.py" "$@"
