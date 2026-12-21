#!/usr/bin/env bash
set -euo pipefail

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
UNINSTALL=0
NO_DAEMON=0

for arg in "$@"; do
    case "$arg" in
        --uninstall|-u) UNINSTALL=1 ;;
        --no-daemon)    NO_DAEMON=1 ;;
        --help|-h)
            echo "Usage: ./install.sh [--uninstall] [--no-daemon]"
            exit 0
            ;;
        *)
            echo "Unknown option: $arg" >&2
            exit 1
            ;;
    esac
done

if [ "$UNINSTALL" -eq 1 ]; then
    echo "Uninstalling PodStudio..."
    systemctl --user disable --now podstudio.service 2>/dev/null || true
    rm -f "$HOME/.config/systemd/user/podstudio.service"
    rm -f "$HOME/.local/bin/podstudio" "$HOME/.local/bin/podstudio-daemon"
    rm -f "$HOME/.local/share/applications/podstudio.desktop"
    systemctl --user daemon-reload 2>/dev/null || true
    echo "PodStudio removed cleanly. (User preferences in ~/.config/podstudio/ were preserved.)"
    exit 0
fi

# Check system dependencies and print distro-specific install hint if missing
check_deps() {
    local missing=()
    command -v python3 >/dev/null 2>&1 || missing+=("python3")
    command -v bluetoothctl >/dev/null 2>&1 || missing+=("bluez (bluetoothctl)")
    command -v pactl >/dev/null 2>&1 || missing+=("pipewire-pulse / pulseaudio-utils (pactl)")
    command -v wpctl >/dev/null 2>&1 || missing+=("wireplumber (wpctl)")
    python3 -c "import gi; gi.require_version('Gtk','4.0'); gi.require_version('Adw','1'); gi.require_version('Rsvg','2.0'); import cairo" 2>/dev/null \
        || missing+=("GTK4 + libadwaita + librsvg + PyGObject + PyCairo")

    if [ "${#missing[@]}" -gt 0 ]; then
        echo "Missing required dependencies:" >&2
        for m in "${missing[@]}"; do echo "  - $m" >&2; done
        echo "" >&2
        if [ -r /etc/os-release ]; then
            . /etc/os-release
            case "${ID:-}" in
                fedora)
                    echo "Install on Fedora:" >&2
                    echo "  sudo dnf install python3-gobject gtk4 libadwaita gtk4-layer-shell librsvg2 python3-cairo playerctl libnotify" >&2 ;;
                arch|cachyos|endeavouros|manjaro)
                    echo "Install on Arch:" >&2
                    echo "  sudo pacman -S python-gobject gtk4 libadwaita gtk4-layer-shell librsvg python-cairo playerctl libnotify" >&2 ;;
                ubuntu|debian|pop|linuxmint)
                    echo "Install on Ubuntu / Debian:" >&2
                    echo "  sudo apt install python3-gi gir1.2-gtk-4.0 gir1.2-adw-1 gir1.2-rsvg-2.0 libgtk4-layer-shell0 gir1.2-gtk4layershell-1.0 python3-cairo playerctl libnotify-bin" >&2 ;;
                opensuse*)
                    echo "Install on openSUSE:" >&2
                    echo "  sudo zypper install python3-gobject gtk4 libadwaita-1-0 gtk4-layer-shell librsvg-2-2 python3-cairo playerctl libnotify-tools" >&2 ;;
            esac
        fi
        exit 1
    fi
}

echo "Installing PodStudio from ${REPO_DIR}..."
check_deps

mkdir -p "$HOME/.local/bin" "$HOME/.local/share/applications" "$HOME/.config/systemd/user"
chmod +x "$REPO_DIR/run.sh" "$REPO_DIR/app.py"
ln -sf "$REPO_DIR/run.sh" "$HOME/.local/bin/podstudio"

# Build & install lightweight Rust AAP daemon
CARGO_BIN="$(command -v cargo || true)"
if [ -z "$CARGO_BIN" ] && [ -x "$HOME/.cargo/bin/cargo" ]; then
    CARGO_BIN="$HOME/.cargo/bin/cargo"
fi

if [ -n "$CARGO_BIN" ]; then
    echo "Building Rust AAP daemon (release)..."
    (cd "$REPO_DIR/daemon-rs" && "$CARGO_BIN" build --release)
    install -m 755 "$REPO_DIR/daemon-rs/target/release/podstudio-daemon" "$HOME/.local/bin/podstudio-daemon"
else
    echo "ERROR: Rust toolchain (cargo) not found. Install via https://rustup.rs and re-run ./install.sh" >&2
    exit 1
fi

cat > "$HOME/.local/share/applications/podstudio.desktop" <<EOF
[Desktop Entry]
Name=PodStudio
Comment=Apple Control Center-inspired AirPods Pro companion for Linux
Exec=${REPO_DIR}/run.sh
Icon=${REPO_DIR}/assets/icon.png
Terminal=false
Type=Application
Categories=AudioVideo;Audio;Settings;
Keywords=airpods;bluetooth;anc;headphones;audio;
StartupWMClass=io.github.podstudio
EOF

if [ "$NO_DAEMON" -eq 0 ] && command -v systemctl >/dev/null 2>&1; then
    install -m 644 "$REPO_DIR/podstudio.service" "$HOME/.config/systemd/user/podstudio.service"
    systemctl --user daemon-reload
    systemctl --user enable --now podstudio.service
fi

echo ""
echo "PodStudio installed!"
echo "  Try the interactive demo anytime: podstudio --demo"
echo "  Uninstall anytime:                ./install.sh --uninstall"
echo ""
echo "Optional Waybar module (~/.config/waybar/config):"
cat <<'JSON'
"custom/airpods": {
    "exec": "$HOME/.local/bin/podstudio --status",
    "return-type": "json",
    "interval": 2,
    "format": "{}",
    "tooltip": true,
    "on-click": "$HOME/.local/bin/podstudio --toggle",
    "on-click-middle": "$HOME/.local/bin/podstudio --cycle-mode",
    "on-click-right": "$HOME/.local/bin/podstudio --quick-connect"
}
JSON
