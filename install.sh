#!/usr/bin/env bash
set -euo pipefail

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

echo "Installing PodStudio from ${REPO_DIR}..."

mkdir -p "$HOME/.local/bin" "$HOME/.local/share/applications" "$HOME/.config/systemd/user"
chmod +x "$REPO_DIR/run.sh" "$REPO_DIR/app.py"
ln -sf "$REPO_DIR/run.sh" "$HOME/.local/bin/podstudio"

if command -v cargo >/dev/null 2>&1 || [ -x "$HOME/.cargo/bin/cargo" ]; then
    CARGO_BIN="$(command -v cargo || echo "$HOME/.cargo/bin/cargo")"
    echo "Building Rust AAP daemon (release)..."
    (cd "$REPO_DIR/daemon-rs" && "$CARGO_BIN" build --release)
    install -m 755 "$REPO_DIR/daemon-rs/target/release/podstudio-daemon" "$HOME/.local/bin/podstudio-daemon"
else
    echo "ERROR: cargo not found. Install Rust (https://rustup.rs) to build podstudio-daemon." >&2
    exit 1
fi

cat > "$HOME/.local/share/applications/podstudio.desktop" <<EOF
[Desktop Entry]
Name=PodStudio
Comment=macOS-style AirPods Pro control center for Linux
Exec=${REPO_DIR}/run.sh
Icon=${REPO_DIR}/assets/icon.png
Terminal=false
Type=Application
Categories=AudioVideo;Audio;Settings;
Keywords=airpods;bluetooth;anc;headphones;audio;
StartupWMClass=io.github.podstudio
EOF

install -m 644 "$REPO_DIR/podstudio.service" "$HOME/.config/systemd/user/podstudio.service"
systemctl --user daemon-reload
systemctl --user enable --now podstudio.service

echo ""
echo "Installed! Add this module to your Waybar config:"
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
