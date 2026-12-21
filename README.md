# PodStudio

A minimal, macOS Control Center-inspired **AirPods Pro** popover for **Linux (Wayland / Hyprland / Waybar)** backed by a tiny **Rust AAP daemon** (~2 MB RAM, <0.1% CPU).

![PodStudio popover preview](screenshots/popover.png)

## Architecture

- **`daemon-rs/` (Rust)** — Native Linux `AF_BLUETOOTH` / `BTPROTO_L2CAP` (`PSM 0x1001`) Apple Accessory Protocol daemon (`556 KB` stripped release binary, ~2 MB RSS). Maintains live battery/ear/mode state, caches last known charging-case battery when the lid closes, handles one-bud auto-pause/resume via MPRIS, sends desktop notifications, writes atomic `$XDG_RUNTIME_DIR/podstudio/state.json`, and exposes a Unix socket IPC (`cmd.sock`).
- **`app.py` / `widgets.py` / `style.css` (GTK 4 + libadwaita + `gtk4-layer-shell`)** — Compact Wayland overlay popover pinned directly below Waybar (`#1F1F21` dark graphite, Apple System Blue `#0A84FF` accent, studio-rendered AirPods Pro product PNGs with lightweight idle-free animations).
- **`assets/`** — Original studio-rendered AirPods Pro Left / Right / Case PNGs and macOS-style app icon, plus MIT-licensed symbolic SVGs for AirPods 3/4 and AirPods Max.

## Features

- **Main Popover**:
  - Live **L / Case / R** battery indicators (caches case % with dim tooltip when the lid closes, since Apple reports `status = 0x04` while sleeping).
  - **Noise Control**: `Off`, `ANC`, `Transparency`, `Adaptive` (+ Adaptive strength slider).
  - **Sound**: macOS Control Center white capsule volume slider + default output switcher.
  - **Microphone**: explicit **`Laptop | AirPods`** switcher (`AAC` stereo ↔ wideband `HFP·mSBC`), mute toggle, and **`Test 3s`** (automatically pauses background media, records 3 s with a live level meter, plays back, and resumes exactly what was playing).
- **Settings Sub-view (`Settings ›`)**:
  - Codec selector (`AAC` / `SBC-XQ`), **Keep Stereo (Anti-HFP)** guard, hardware **Mic Side** (`Auto` / `L` / `R`), **Tone Volume**, `Auto-Pause`, `Conversation Awareness`, `Personalized Volume`, `One-Bud ANC`, `Notifications`, **Press & Hold Cycle** bitmask, device metadata (`Model`, `Serial`, `Firmware`, `Address`, `Daemon`), and collapsible **AAP Log**.
- **Waybar Module**:
  - Shows live minimum bud battery (`󰋋 87%`) or codec (`󰋋 AAC`) with full L/R/Case tooltip.
  - **Left-click**: toggle popover · **Middle-click**: cycle Noise Control mode · **Right-click**: quick connect/disconnect.

## Requirements

- Linux with BlueZ (`bluetoothctl`), PipeWire + WirePlumber (`pactl`, `wpctl`)
- Rust toolchain (`cargo` / `rustc`) to build `podstudio-daemon`
- Python 3.10+ with PyGObject (`gi`), GTK 4, libadwaita, Cairo, Librsvg, Pillow (optional for regenerating assets)
- `gtk4-layer-shell` (for Wayland overlay anchoring under Waybar)
- `playerctl` (auto-pause & mic test) and `libnotify` (`notify-send`)

On **Fedora**:
```bash
sudo dnf install python3-gobject gtk4 libadwaita gtk4-layer-shell librsvg2 python3-cairo playerctl libnotify
```

## Quick Install

```bash
chmod +x install.sh
./install.sh
```

Then add the `custom/airpods` block printed by `install.sh` to `~/.config/waybar/config` and reload Waybar.

## Bluetooth Tips for AirPods on Linux

- If newer AirPods Pro fail to pair under BlueZ default `dual` mode, set `ControllerMode = bredr` in `/etc/bluetooth/main.conf` under `[General]`, restart `bluetooth`, pair in white-flashing mode, and optionally revert to `dual` afterwards if you use BLE peripherals.
- Set `Experimental = true` and `FastConnectable = true` under `[General]` for cleaner connectivity.
- Note on microphone switching: some Flatpak apps (such as Spotify) may lose their PipeWire client after an `A2DP ↔ HFP` card profile switch and need a quick reopen.

## Credits

- AAP / AACP protocol definitions referenced from [librepods-org/librepods](https://github.com/librepods-org/librepods).
- Fallback symbolic SVGs for AirPods 3/4 and AirPods Max (`pods-buds-symbolic.svg`, `pods-max-symbolic.svg`) from [superultrainc/pods](https://github.com/superultrainc/pods) (MIT License).

## License

MIT — see [LICENSE](LICENSE).
