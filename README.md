<div align="center">

<img src="docs/hero-banner.png" alt="PodStudio: AirPods and Beats on Linux and Windows" width="100%" />

# PodStudio

**Your AirPods and Beats, at home on Linux and Windows.**

[![CI](https://github.com/aleixbertranandreu/podstudio/actions/workflows/ci.yml/badge.svg?branch=v2)](https://github.com/aleixbertranandreu/podstudio/actions/workflows/ci.yml)
[![Windows driver](https://github.com/aleixbertranandreu/podstudio/actions/workflows/windows-driver.yml/badge.svg?branch=v2)](https://github.com/aleixbertranandreu/podstudio/actions/workflows/windows-driver.yml)
[![License: MIT](https://img.shields.io/badge/core-MIT-blue.svg)](LICENSE)

</div>

PodStudio is a small native app that gives AirPods and Beats what they have on an
iPhone: battery for each bud and the case, noise control, ear detection with
auto-pause, a pop-up when you open the case, and every setting your model supports.
It lives in the tray, follows your system's light or dark theme, and stays out of the
way.

<div align="center">
<table>
  <tr>
    <td align="center"><img src="docs/v2/preview-dark.png" width="260" alt="AirPods Pro 3 in dark mode" /></td>
    <td align="center"><img src="docs/v2/preview-light.png" width="260" alt="AirPods 4 in light mode" /></td>
    <td align="center"><img src="docs/v2/open-lid-popup.png" width="240" alt="Pop-up when the case opens" /></td>
  </tr>
  <tr>
    <td align="center"><img src="docs/v2/airpods-max.png" width="260" alt="AirPods Max" /></td>
    <td align="center"><img src="docs/v2/beats-fit-pro.png" width="260" alt="Beats Fit Pro in light mode" /></td>
    <td align="center"><img src="docs/v2/pro-light.png" width="260" alt="PodStudio Pro page during the trial" /></td>
  </tr>
</table>
</div>

## Install

Download the latest build from [Releases](https://github.com/aleixbertranandreu/podstudio/releases):

| | |
| --- | --- |
| **Windows 10 / 11** | `.msi` or `-setup.exe` |
| **Linux** | `.AppImage`, `.deb` or `.rpm`, plus the `podstudio` CLI |

On Hyprland and other tiling compositors, see [docs/hyprland.md](docs/hyprland.md)
for the window rules, the Waybar module and autostart.

## Free and Pro

Everything you need day to day is free. **PodStudio Pro** is a one-time purchase
that covers every 2.x release, and every install starts with a 30-day Pro trial,
no account needed.

| | Free | Pro |
| --- | :---: | :---: |
| Linux: battery, noise control, ear detection, every device setting | ✓ | ✓ |
| Windows: battery, open-lid pop-up, ear detection, volume and mic | ✓ | ✓ |
| Tray, light and dark themes, Waybar CLI | ✓ | ✓ |
| Windows: noise control and device settings (PodStudio driver) | | ✓ |
| Equalizer | | ✓ |
| Head tracking and OpenTrack output | | ✓ |
| Conversation boost | | ✓ |

Licenses are verified offline; PodStudio never phones home. How sales and licenses
work: [docs/selling.md](docs/selling.md).

---

## Supported devices

`podstudio-core` maps each Bluetooth product id to what that model can do, and the app only shows the controls your device supports.

| Family | Supported Models (`PID`) | Capabilities |
|---|---|---|
| **AirPods Pro** | Pro 1 (`0x200E`), Pro 2 Lightning (`0x2014`), Pro 2 USB-C (`0x2024`), **Pro 3 (`0x2027`)** | ANC, Transparency, Adaptive*, Off Unlock (`0x34`)*, Conversation Awareness*, Head Gestures*, IMU Head Tracking, Custom Transparency, Case Battery |
| **AirPods** | Gen 1 (`0x2002`), Gen 2 (`0x200F`), Gen 3 (`0x2013`), AirPods 4 (`0x2019`), **AirPods 4 ANC (`0x201B`)** | Ear Detection, Auto-Pause, Stem Controls, Head Tracking (Gen 3/4), Full ANC/Adaptive/Head Gestures on 4 ANC |
| **AirPods Max** | Lightning (`0x200A`), **USB-C (`0x201F`)** | Single Battery, ANC / Transparency / Off, Digital Crown Direction (`0x1C`), Head Tracking IMU |
| **Beats In-Ear** | Powerbeats³ (`0x2003`), BeatsX (`0x2005`), Powerbeats Pro (`0x200B`), Powerbeats (`0x200D`), Beats Flex (`0x2010`), Studio Buds (`0x2011`), **Beats Fit Pro (`0x2012`)**, Studio Buds+ (`0x2016`), Solo Buds (`0x2026`), **Powerbeats Pro 2 (`0x2028`)** | Model-specific ANC/Transparency, Adaptive (Powerbeats Pro 2), Ear Detection, Case Battery |
| **Beats Over-Ear** | Solo³ (`0x2006`), Studio³ (`0x2009`), Solo Pro (`0x200C`), **Studio Pro (`0x2017`)**, **Solo 4 (`0x2025`)** | Single Battery, ANC/Transparency (ANC models), Head Tracking IMU (Studio Pro / Solo 4) |

---

## Protocol

PodStudio speaks the Apple Accessory Protocol (AAP) over Bluetooth Classic L2CAP `PSM 0x1001`, and reads Apple Continuity BLE advertisements (`0x004C`, type `0x07`) without root:

| Transport | Opcode / ID | Function |
|---|---|---|
| **L2CAP `0x1001`** | `0x0001` / `0x004D` / `0x000F` | Session handshake, H1/H2 extended feature flags, notification subscription |
| **L2CAP `0x1001`** | `0x0004` | Real-time Left / Right / Case / Single battery levels & charging state (with closed-case `status=0x04` caching) |
| **L2CAP `0x1001`** | `0x0006` | Optical in-ear detection (`in_ear_count` 1-bud aware auto-pause & exact MPRIS2/SMTC resume) |
| **L2CAP `0x1001`** | `0x0009` (`0x0D`, `0x1A`, `0x1B`, `0x1C`, `0x1F`, `0x26`, `0x28`, `0x2E`, `0x34`, `0x36`, `0x38`) | Listening Mode, Cycle Mask, One-Bud ANC, Digital Crown, Chime Volume, Adaptive Volume, Conversation Awareness, Auto-ANC Strength, **Pro 3 Off-Mode Unlock (`0x34`)**, Head Gestures (`0x36`), Loud Sound Reduction (`0x38`), Stem Remapping (`0x16`/`0x17`) |
| **L2CAP `0x1001`** | `0x0017` | **Live Head-Tracking IMU stream** (Yaw / Pitch / Roll + 6-DOF OpenTrack UDP bridge `127.0.0.1:4242`) |
| **L2CAP `0x1001`** | `0x001A` | **On-chip device rename** (UTF-8 up to 64 bytes) |
| **L2CAP `0x1001`** | `0x001D` | Hardware model number (`A3064`), real firmware version, serial & device metadata |
| **L2CAP `0x1001`** | `0x004B` | Live Conversation Awareness voice activity alerts (byte-9 state parser, zero false positives) |
| **L2CAP `0x1001`** | `0x0053` | Custom Transparency Amplification, Balance, Tone, Ambient NR & Conversation Boost |
| **BLE `0x004C`** | Type `0x07` | **Zero-driver Proximity Pairing** decoder (L/R/Case battery nibbles, flip bit, rolling lid-open counter for iOS-style pop-up) |

---

## Architecture

```mermaid
flowchart TB
    UI["Tauri v2 desktop app (React)<br/>Tray popover · Open-lid pop-up"]
    CLI["podstudio CLI<br/>Waybar JSON · keybinds · headless daemon"]
    CORE["podstudio-core (platform-independent Rust)<br/>Model matrix · AAP codec · BLE 0x004C · OpenTrack · Licensing"]

    subgraph LINUX["Linux (Zero Driver · Zero Polling)"]
        L_DBUS["zbus Native D-Bus<br/>BlueZ Signals · BLE 0x004C · MPRIS2"]
        L_L2CAP["AF_BLUETOOTH L2CAP<br/>PSM 0x1001"]
        L_PW["PipeWire Audio & 5-Band EQ<br/>AAC / SBC-XQ / Anti-HFP / 3s Mic Test"]
    end

    subgraph WINDOWS["Windows 10 / 11 (Dual Mode)"]
        W_BLE["WinRT BLE Watcher (0x004C)<br/>Driverless Standard Mode"]
        W_AUD["WASAPI + SMTC<br/>Volume / Mic / Auto-Pause"]
        W_KMDF["drivers/windows-kmdf (PodStudioAAP.sys)<br/>KMDF BRB_L2CA_OPEN_CHANNEL PSM 0x1001"]
    end

    UI --> CORE
    CLI --> L_DBUS
    CORE --> LINUX
    CORE --> WINDOWS
```

---

## Building from source

```sh
# Rust workspace: core, Linux and Windows backends, CLI, license tool
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings

# Desktop app (Linux needs webkit2gtk-4.1)
cd apps/desktop
npm install
npm run tauri dev
```

Append `?tier=trial`, `?device=airpods_max`, `?theme=light` or `?view=settings` to the
Vite dev URL to preview any state in a browser.

The Windows driver lives in [drivers/windows-kmdf](drivers/windows-kmdf/README.md).
Releases, signing and store submissions are covered in [docs/releasing.md](docs/releasing.md).

## Repository

| Path | |
| --- | --- |
| `crates/podstudio-core` | Model matrix, AAP and BLE codecs, licensing |
| `crates/podstudio-linux` | BlueZ, L2CAP, PipeWire and MPRIS backend |
| `crates/podstudio-windows` | WinRT BLE, WASAPI, SMTC and driver bridge |
| `crates/podstudio-cli` | `podstudio` command and Waybar module |
| `crates/podstudio-license-tool` | Key generation and manual license issuing |
| `apps/desktop` | Tauri app |
| `drivers/windows-kmdf` | L2CAP driver for full control on Windows |
| `services/license` | License issuer for Stripe checkouts |

## License

The Rust crates and the app's source are [MIT](LICENSE) licensed. PodStudio Pro
licenses unlock the Pro features in official builds. PodStudio is not affiliated
with Apple or Beats.
