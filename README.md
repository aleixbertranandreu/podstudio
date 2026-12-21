<p align="center">
  <img src="docs/hero-banner.png" alt="PodStudio — AirPods Pro 3 reverse-engineered for Linux" width="100%" />
</p>

<p align="center">
  <a href="https://github.com/aleixbertranandreu/podstudio/actions/workflows/ci.yml">
    <img src="https://img.shields.io/github/actions/workflow/status/aleixbertranandreu/podstudio/ci.yml?branch=main&style=flat-square&logo=githubactions&logoColor=white&label=CI" alt="CI" />
  </a>
  <img src="https://img.shields.io/badge/Rust-Daemon%20%C2%B7%202%20MB%20RAM-0A84FF?style=flat-square&logo=rust&logoColor=white" alt="Rust Daemon" />
  <img src="https://img.shields.io/badge/Protocol-AAP%20L2CAP%200x1001-1F1F21?style=flat-square&logo=bluetooth&logoColor=white" alt="AAP Protocol" />
  <img src="https://img.shields.io/badge/Hardware-AirPods%20Pro%203%20(A3064)-30D158?style=flat-square&logo=apple&logoColor=white" alt="AirPods Pro 3" />
  <a href="LICENSE">
    <img src="https://img.shields.io/badge/License-MIT-555555?style=flat-square" alt="MIT License" />
  </a>
</p>

<h3 align="center">
  Bring the native macOS / iPhone AirPods experience to Linux — powered by reverse-engineered AirPods Pro 3 AAP protocol packets and a 563 KB Rust daemon.
</h3>

<p align="center">
  <a href="#live-demo">Live Demo</a> ·
  <a href="#reverse-engineered-protocol">Protocol</a> ·
  <a href="#architecture">Architecture</a> ·
  <a href="#installation">Installation</a> ·
  <a href="#desktop-integration">Waybar & Compositors</a> ·
  <a href="#cli--keybindings">CLI</a>
</p>

---

## Why PodStudio?

On Linux, AirPods connect over standard Bluetooth A2DP — which means **no battery percentages**, **no Noise Cancellation / Transparency / Adaptive control**, **no In-Ear Auto-Pause**, and apps constantly **hijacking your AAC stereo stream into muffled 8 kHz hands-free mono** the instant a microphone is requested.

**PodStudio** speaks Apple's proprietary **Apple Accessory Protocol (AAP / AACP)** directly over Bluetooth **L2CAP `PSM 0x1001`**, validated against live **AirPods Pro 3 (`0x2027` / `A3064`)** packet captures, and pairs a **2 MB Rust background daemon** with a **native macOS Control Center-inspired GTK 4 popover**.

---

## Live Demo

<p align="center">
  <img src="docs/demo.gif" alt="PodStudio live demo showing Noise Control, Adaptive Level, Volume, Settings, and Dark/Light themes" width="380" />
</p>

<p align="center">
  <em>Recorded directly from <code>podstudio --demo-tour</code> — zero mockups. Try it yourself with <code>podstudio --demo</code> (no AirPods required).</em>
</p>

### Dark, Light & Settings

<table>
  <tr>
    <td align="center" width="33%">
      <img src="docs/preview-dark.png" alt="PodStudio Dark Mode" width="280" /><br/>
      <sub><b>Dark Graphite (<code>#1F1F21</code>)</b> · ANC Active</sub>
    </td>
    <td align="center" width="33%">
      <img src="docs/preview-light.png" alt="PodStudio Light Mode" width="280" /><br/>
      <sub><b>Light Porcelain (<code>#F2F2F7</code>)</b> · Transparency</sub>
    </td>
    <td align="center" width="33%">
      <img src="docs/settings-dark.png" alt="PodStudio Settings" width="280" /><br/>
      <sub><b>Settings Sub-View</b> · Codec, Mic &amp; AAP</sub>
    </td>
  </tr>
</table>

---

## Key Features

| Area | What you get |
| :--- | :--- |
| **Noise Control** | One-click **Off**, **Noise Cancellation**, **Transparency**, and **Adaptive Audio** (+ live **Adaptive Level** slider `0–100%`). Automatically sends `0x34 = 0x01` (*Allow Off Mode*) required by AirPods Pro 2/3 firmware. |
| **Auto-Popup on Connect** | Just like macOS & iOS: when your AirPods connect, PodStudio slides open below your bar and auto-dismisses after 5 s unless you hover or interact with it (toggleable in Settings). |
| **Real Battery + Case Cache** | Live **Left / Case / Right** percentages with charging indicators. When the charging case lid closes and Apple sends `status = 0x04` (sleeping), PodStudio caches the last known % per device and displays it dimmed with a timestamp tooltip. |
| **One-Bud Ear Auto-Pause** | Removing **even a single AirPod** (`2 → 1` or `1 → 0`) pauses active MPRIS media (Spotify, browsers, VLC, mpv). Putting it back resumes **only** the players PodStudio paused. |
| **Studio-Grade Audio & Mic** | Keeps **AAC** stereo locked by disabling WirePlumber's unwanted HFP auto-switch, with 1-click **AAC ↔ SBC-XQ** switching, explicit **Laptop ↔ AirPods Mic (`HFP·mSBC`)** toggle, hardware **Mic Side (`Auto / L / R`)**, and **Test 3s** (pauses media → records with live RMS meter → plays back → resumes media). |
| **AirPods Pro 3 Smart Controls** | **Conversation Awareness** (with fixed `0x4B` byte-9 speech parser), **Personalized Volume**, **One-Bud ANC**, **Tone & Chime Volume**, **Press & Hold Cycle** bitmask, live **Model / Serial / Firmware** readout, and collapsible **AAP Packet Log**. |
| **Featherlight Rust Core** | `563 KB` stripped release binary (`daemon-rs/`) consuming **~2.2 MB RSS** and **0.0% idle CPU**, speaking native Linux `AF_BLUETOOTH` L2CAP sockets with zero runtime bloat. |
| **Universal Linux Support** | Native Wayland overlay (`gtk4-layer-shell`) on **Hyprland, Sway, Niri, River**, automatic floating-window fallback on **GNOME, KDE, and X11**. |

---

## Reverse-Engineered Protocol

PodStudio opens a `SOCK_SEQPACKET` Bluetooth L2CAP socket on **`PSM 0x1001`** directly from Rust (`daemon-rs/src/aap.rs`) and exchanges framed AACP packets prefixed with `04 00 04 00`:

| Feature | Opcode / Command | Payload / Notes (Verified on AirPods Pro 3 · `0x2027` / `A3064`) |
| :--- | :--- | :--- |
| **Handshake** | `00 00 04 00 01 00 02 00 ...` | 16-byte session init; AirPods drop packets until acknowledged |
| **Feature Unlock** | `4D 00 FF 00 ...` | Unlocks Adaptive Audio & Conversation Awareness on non-Apple hosts |
| **Notifications** | `0F 00 FF FF FF FF` | Subscribes to async battery, ear, mode & metadata broadcasts |
| **Allow Off Mode** | `09 00 34 01` | Required on AirPods Pro 2/3 (iOS 18+ FW) before selecting `Off` |
| **Listening Mode** | `09 00 0D <mode>` | `01` Off · `02` ANC · `03` Transparency · `04` Adaptive |
| **Battery Broadcast** | `04 00 <count> ...` | Components: `04` Left · `02` Right · `08` Case (`status=04` = closed lid) |
| **Ear Detection** | `06 00 <pri> <sec>` | `00` In Ear · `01` Out of Ear · `02` In Case |
| **Conversation Alert** | `4B 00 02 00 01 <lvl>` | `lvl` at byte 9: `01`/`02` speaking started · `03` stopped |
| **Smart Settings** | `09 00 <id> <val>` | `01` Mic Side · `1A` Cycle Mask · `1B` One-Bud ANC · `1F` Chime · `26` Adaptive Vol · `28` Conv. Detect · `2E` Auto-ANC Strength |
| **Device Metadata** | `1D 00 ...` | NUL-delimited model (`A3064`), serial, and firmware strings |

---

## Architecture

```mermaid
flowchart LR
    AP["AirPods Pro 3\n(Bluetooth 0x2027)"]
    L2["L2CAP PSM 0x1001\n(AF_BLUETOOTH)"]
    RS["podstudio-daemon\n(Rust · 2 MB RAM)"]
    IPC["state.json + cmd.sock\n($XDG_RUNTIME_DIR/podstudio)"]
    UI["GTK 4 + libadwaita\nControl Center Popover"]
    WB["Waybar / CLI\n(podstudio --status)"]
    SYS["PipeWire + BlueZ + MPRIS\n(AAC / HFP·mSBC / Auto-Pause)"]

    AP <==>|AAP Binary Packets| L2
    L2 <==>|SOCK_SEQPACKET| RS
    RS <-->|Audio & Auto-Pause| SYS
    RS -->|Atomic Snapshot| IPC
    IPC <-->|Unix Socket IPC| UI
    IPC -->|Zero-Overhead JSON| WB
```

---

## Installation

### 1. Install Dependencies

<details open>
<summary><b>Fedora</b></summary>

```bash
sudo dnf install python3-gobject gtk4 libadwaita gtk4-layer-shell librsvg2 python3-cairo playerctl libnotify
```
</details>

<details>
<summary><b>Arch Linux / CachyOS / EndeavourOS</b></summary>

```bash
sudo pacman -S python-gobject gtk4 libadwaita gtk4-layer-shell librsvg python-cairo playerctl libnotify
```
</details>

<details>
<summary><b>Ubuntu / Debian</b></summary>

```bash
sudo apt install python3-gi gir1.2-gtk-4.0 gir1.2-adw-1 gir1.2-rsvg-2.0 \
  libgtk4-layer-shell0 gir1.2-gtk4layershell-1.0 python3-cairo playerctl libnotify-bin
```
</details>

<details>
<summary><b>openSUSE</b></summary>

```bash
sudo zypper install python3-gobject gtk4 libadwaita-1-0 gtk4-layer-shell librsvg-2-2 python3-cairo playerctl libnotify-tools
```
</details>

*(Requires Rust toolchain (`cargo`) from [rustup.rs](https://rustup.rs) to compile the lightweight `podstudio-daemon` binary.)*

### 2. Clone & Install

```bash
git clone git@github.com:aleixbertranandreu/podstudio.git
cd podstudio
./install.sh
```

`install.sh` builds the stripped Rust daemon (`~/.local/bin/podstudio-daemon`), symlinks `~/.local/bin/podstudio`, creates the desktop entry, and enables the `podstudio.service` user unit. No `sudo` needed — works cleanly on immutable distros (Silverblue, Bazzite) too.

To remove everything cleanly:
```bash
./install.sh --uninstall
```

---

## Desktop Integration

### Waybar

Add `"custom/airpods"` to `modules-right` in `~/.config/waybar/config`:

```jsonc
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
```

Optional styling in `~/.config/waybar/style.css`:

```css
#custom-airpods { padding: 0 8px; border-radius: 8px; }
#custom-airpods.connected { color: #30D158; }
#custom-airpods.disconnected { opacity: 0.72; }
```

### Hyprland

```ini
# Optional frosted blur (if global Hyprland blur is enabled)
layerrule = blur, podstudio
layerrule = ignorealpha 0.25, podstudio

# Optional keybindings
bind = $mainMod, P, exec, podstudio toggle
bind = $mainMod SHIFT, P, exec, podstudio cycle
```

### Sway / Niri / GNOME / KDE / X11

- **Sway / Niri / River:** Works out of the box with `gtk4-layer-shell` overlay anchoring and Waybar.
- **GNOME / KDE / X11:** `run.sh` automatically detects the absence of layer-shell support and opens PodStudio as a clean floating window with zero `LD_PRELOAD` warnings.

---

## CLI & Keybindings

```bash
podstudio                  # Open popover
podstudio toggle           # Toggle popover open/closed
podstudio anc              # Switch to Active Noise Cancellation
podstudio transparency     # Switch to Transparency
podstudio adaptive         # Switch to Adaptive Audio
podstudio off              # Turn Noise Control Off
podstudio cycle            # Cycle through enabled Noise Control modes
podstudio connect          # Connect AirPods & route audio output
podstudio disconnect       # Disconnect AirPods
podstudio status           # Waybar JSON output
podstudio --demo           # Interactive AirPods Pro 3 demo (no hardware needed)
podstudio --theme light    # Launch with Light theme override
```

---

## Bluetooth & Audio Tips for AirPods Pro on Linux

<details>
<summary><b>AirPods Pro 2 / 3 fail to pair or enter a connect loop under BlueZ</b></summary>

BlueZ's default `ControllerMode = dual` can conflict with Apple's dual BR/EDR + BLE negotiation during initial pairing. Edit `/etc/bluetooth/main.conf`:

```ini
[General]
ControllerMode = bredr
FastConnectable = true
Experimental = true
```

Then restart Bluetooth (`sudo systemctl restart bluetooth`) and pair while the case LED flashes **white** (lid open + hold back button on Pro 1/2, or double-tap the front of the case on Pro 3). If you use BLE peripherals (mice/keyboards), you can switch `ControllerMode` back to `dual` after pairing succeeds.
</details>

<details>
<summary><b>Why is the case battery sometimes dimmed?</b></summary>

AirPods only transmit charging-case telemetry over AAP while the case lid is open (or an earbud sits inside). Once closed, Apple reports `status = 0x04` (disconnected). PodStudio caches the last valid reading per device in `~/.config/podstudio/config.json` and refreshes it automatically the next time you crack the lid open.
</details>

<details>
<summary><b>Switching back from AirPods Mic to AAC stereo with Flatpak Spotify</b></summary>

PodStudio keeps **AAC stereo** protected by default (`Keep Stereo (Anti-HFP)`). When you explicitly switch to `Microphone → AirPods` (`HFP·mSBC` wideband) and back to `Laptop` (`AAC`), some sandboxed apps (such as Flatpak Spotify) can drop their PipeWire stream and may require a quick reopen.
</details>

---

## Credits & Acknowledgments

- AAP / AACP reverse-engineering documentation from [librepods-org/librepods](https://github.com/librepods-org/librepods)
- AirPods Pro 3 `0x34` (*Allow Off Mode*) insight from [olegoonline/airpods-pro-linux](https://github.com/olegoonline/airpods-pro-linux) (MIT)
- Fallback symbolic SVGs for AirPods 3/4 and AirPods Max from [superultrainc/pods](https://github.com/superultrainc/pods) (MIT)

## License

MIT — see [LICENSE](LICENSE).
