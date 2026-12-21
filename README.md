<div align="center">

<img src="docs/hero-banner.png" alt="PodStudio v2 — Apple AirPods & Beats Control Center for Linux & Windows" width="100%" />

# PodStudio v2

**Reverse-engineered Apple AirPods & Beats Control Center for Linux & Windows.**  
*Native Rust AAP + BLE Continuity `0x004C` engine · Tauri v2 120fps Spring UI · Windows KMDF L2CAP Driver*

[![PodStudio v2 CI](https://github.com/aleixbertranandreu/podstudio/actions/workflows/ci.yml/badge.svg?branch=v2)](https://github.com/aleixbertranandreu/podstudio/actions/workflows/ci.yml)
[![Windows KMDF Driver](https://github.com/aleixbertranandreu/podstudio/actions/workflows/windows-driver.yml/badge.svg?branch=v2)](https://github.com/aleixbertranandreu/podstudio/actions/workflows/windows-driver.yml)
[![Rust](https://img.shields.io/badge/Core-Rust_Workspace-orange?logo=rust&logoColor=white)](Cargo.toml)
[![Tauri v2](https://img.shields.io/badge/UI-Tauri_v2_·_120fps-24C8DB?logo=tauri&logoColor=white)](apps/desktop)
[![License: MIT](https://img.shields.io/badge/Core_License-MIT-blue.svg)](LICENSE)

</div>

---

## Visual Tour (Retina 2x Captures)

<div align="center">
<table>
  <tr>
    <td align="center" width="33%">
      <img src="docs/v2/preview-dark.png" width="240" alt="PodStudio v2 Dark Mode — AirPods Pro 3" /><br/>
      <sub><b>AirPods Pro 3 · Dark Mode</b><br/>L/Case/R batteries, ANC/Adaptive, AAC</sub>
    </td>
    <td align="center" width="33%">
      <img src="docs/v2/preview-light.png" width="240" alt="PodStudio v2 Light Mode — Porcelain" /><br/>
      <sub><b>Sequoia Porcelain · Light Mode</b><br/>Auto OS-sync Dark / Light / Auto</sub>
    </td>
    <td align="center" width="33%">
      <img src="docs/v2/open-lid-popup.png" width="240" alt="iOS Open-Lid BLE Proximity Pop-up" /><br/>
      <sub><b>iOS-Style Open-Lid Pop-up</b><br/>BLE Continuity 0x004C proximity trigger</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="33%">
      <img src="docs/v2/airpods-max.png" width="240" alt="AirPods Max Adaptive Capability UI" /><br/>
      <sub><b>AirPods Max (USB-C)</b><br/>Single battery · 3-mode ANC · Digital Crown</sub>
    </td>
    <td align="center" width="33%">
      <img src="docs/v2/beats-fit-pro.png" width="240" alt="Beats Fit Pro Capability UI" /><br/>
      <sub><b>Beats Fit Pro</b><br/>Obsidian studio assets · Capability-aware</sub>
    </td>
    <td align="center" width="33%">
      <img src="docs/v2/settings-dark.png" width="240" alt="PodStudio v2 Settings & Pro Lab" /><br/>
      <sub><b>Settings &amp; Pro Studio Lab</b><br/>Rename 0x1A · Head Tracking IMU · 5-Band EQ</sub>
    </td>
  </tr>
</table>
</div>

---

## Complete Apple & Beats Ecosystem (26 Models)

`podstudio-core` maps Bluetooth Product IDs (`VID 0x004C`) and Apple Continuity BLE Model IDs to an exact **`DeviceCapabilities`** matrix so the interface automatically adapts per headphone — hiding unavailable features (such as Adaptive on AirPods Max/Beats, or Noise Control on open-ear AirPods 1–4):

| Family | Supported Models (`PID`) | Capabilities |
|---|---|---|
| **AirPods Pro** | Pro 1 (`0x200E`), Pro 2 Lightning (`0x2014`), Pro 2 USB-C (`0x2024`), **Pro 3 (`0x2027`)** | ANC, Transparency, Adaptive*, Off Unlock (`0x34`)*, Conversation Awareness*, Head Gestures*, IMU Head Tracking, Custom Transparency, Case Battery |
| **AirPods** | Gen 1 (`0x2002`), Gen 2 (`0x200F`), Gen 3 (`0x2013`), AirPods 4 (`0x2019`), **AirPods 4 ANC (`0x201B`)** | Ear Detection, Auto-Pause, Stem Controls, Head Tracking (Gen 3/4), Full ANC/Adaptive/Head Gestures on 4 ANC |
| **AirPods Max** | Lightning (`0x200A`), **USB-C (`0x201F`)** | Single Battery, ANC / Transparency / Off, Digital Crown Direction (`0x1C`), Head Tracking IMU |
| **Beats In-Ear** | Powerbeats³ (`0x2003`), BeatsX (`0x2005`), Powerbeats Pro (`0x200B`), Powerbeats (`0x200D`), Beats Flex (`0x2010`), Studio Buds (`0x2011`), **Beats Fit Pro (`0x2012`)**, Studio Buds+ (`0x2016`), Solo Buds (`0x2026`), **Powerbeats Pro 2 (`0x2028`)** | Model-specific ANC/Transparency, Adaptive (Powerbeats Pro 2), Ear Detection, Case Battery |
| **Beats Over-Ear** | Solo³ (`0x2006`), Studio³ (`0x2009`), Solo Pro (`0x200C`), **Studio Pro (`0x2017`)**, **Solo 4 (`0x2025`)** | Single Battery, ANC/Transparency (ANC models), Head Tracking IMU (Studio Pro / Solo 4) |

---

## Reverse-Engineered Wire Protocol (`podstudio-core`)

PodStudio speaks native **Apple Accessory Protocol (AAP / AACP)** over Bluetooth Classic L2CAP **`PSM 0x1001`** and decodes **Apple Continuity BLE (`Company ID 0x004C`, Type `0x07`)** proximity advertisements without root privileges:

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

## Cross-Platform Architecture

```mermaid
flowchart TB
    UI["Tauri v2 Desktop App (React + Motion 120fps Springs)<br/>Control Center Popover (<16ms) · iOS Open-Lid Pop-up · Native Tray"]
    CLI["podstudio-cli (<5ms)<br/>Waybar JSON · Hyprland Keybinds · Headless Daemon"]
    CORE["podstudio-core (OS-Agnostic Rust Crate)<br/>26-Model Matrix · AAP Codec · BLE 0x004C · OpenTrack UDP · Entitlements"]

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

## Open-Core Commercial Model (Free vs Pro)

| Feature | PodStudio Free (MIT Open-Source) | PodStudio Pro |
|---|:---:|:---:|
| Linux Full Native AAP (`L2CAP 0x1001`) + Zero-Polling D-Bus | ✓ | ✓ |
| Windows Driverless Mode (BLE `0x004C`, Battery, Open-Lid Pop-up, WASAPI, SMTC) | ✓ | ✓ |
| Dark / Light / Auto Sequoia UI + Multi-Model Studio Assets + Tray + Waybar CLI | ✓ | ✓ |
| 1-Click WHQL-Signed Windows KMDF L2CAP Driver (`PodStudioAAP.sys` — Full ANC/AAP) | Manual Dev Build | ✓ |
| Live 3D Head-Tracking IMU (`0x17`) + OpenTrack 6-DOF UDP Bridge | — | ✓ |
| 5-Band Studio EQ + Custom Transparency & Conversation Boost (`0x53`) | — | ✓ |
| Automatic Delta Updates | — | ✓ |

---

## Building from Source

### 1. Rust Workspace (Core, Linux, Windows, CLI)
```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build --release -p podstudio-cli
```

### 2. Tauri v2 Desktop App
```bash
cd apps/desktop
npm install
npm run build        # TypeScript + Vite production bundle
npm run tauri dev    # Launch native desktop app (Linux requires webkit2gtk4.1-devel)
```

### 3. Windows KMDF Driver (`drivers/windows-kmdf`)
See [drivers/windows-kmdf/README.md](drivers/windows-kmdf/README.md) for local WDK MSBuild instructions, test-signing setup, and Microsoft Partner Center WHQL signing flow.

---

## License

Core workspace crates (`podstudio-core`, `podstudio-linux`, `podstudio-windows`, `podstudio-cli`) and base UI are licensed under the [MIT License](LICENSE).
