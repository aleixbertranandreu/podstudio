<div align="center">

<img src="docs/hero-banner.png" alt="PodStudio showing battery and noise control for AirPods Pro" width="100%" />

# PodStudio

**Your AirPods and Beats, at home on Linux.** Windows in beta.

[![CI](https://github.com/aleixbertranandreu/podstudio/actions/workflows/ci.yml/badge.svg)](https://github.com/aleixbertranandreu/podstudio/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

</div>

PodStudio is a small app that lives in your tray and gives AirPods and Beats what they
have on an iPhone: battery for each bud and the case, noise control, ear detection, a
pop-up when you open the case, and the settings your model supports.

It's free and open source. No account, no telemetry, no network access.

<div align="center">
<table>
  <tr>
    <td align="center"><img src="docs/v2/preview-dark.png" width="260" alt="AirPods Pro 3 in dark mode" /></td>
    <td align="center"><img src="docs/v2/preview-light.png" width="260" alt="Adaptive mode in light mode" /></td>
    <td align="center"><img src="docs/v2/open-lid-popup.png" width="240" alt="Pop-up when the case opens" /></td>
  </tr>
  <tr>
    <td align="center"><img src="docs/v2/airpods-max.png" width="260" alt="AirPods Max" /></td>
    <td align="center"><img src="docs/v2/beats-fit-pro.png" width="260" alt="Beats Fit Pro in light mode" /></td>
    <td align="center"><img src="docs/v2/equalizer.png" width="260" alt="Equalizer" /></td>
  </tr>
</table>
</div>

## What works where

| | Linux | Windows (beta) |
| --- | :---: | :---: |
| Battery for each bud and the case | ✓ | ✓, in steps of 10% |
| Pause when you take them off | ✓ | ✓ |
| Pop-up when the case opens | ✓ | ✓ |
| Volume | ✓ | ✓ |
| Noise control | ✓ | – |
| Settings stored in the headphones | ✓ | – |
| Equalizer | ✓ (WirePlumber 0.5+) | – |
| Codec, microphone choice and test | ✓ | – |
| Head tracking, with OpenTrack output | ✓ | – |
| Connect and disconnect from the app | ✓ | – |

Windows only lets kernel drivers open the channel that noise control needs, and only loads
drivers signed by Microsoft. PodStudio doesn't ask you to turn off Secure Boot to get
around that. There's an [experimental driver](drivers/windows-kmdf/README.md) for
developers, not connected to the app yet.

The interface follows your system's language: English, Spanish or Catalan.

### Alternatives

- **[LibrePods](https://github.com/librepods-org/librepods)** covers Android and Linux,
  has a large community and goes further with the protocol, including hearing aid features.
- **[MagicPods](https://magicpods.app/)** is a paid, mature app for Windows.

PodStudio's focus is a small, native-feeling app for the Linux desktop, with a CLI for bars
and shortcuts and an equalizer that only touches your headphones.

## Install

Download from [Releases](https://github.com/aleixbertranandreu/podstudio/releases):

| | |
| --- | --- |
| **Linux** | `.AppImage`, `.deb` or `.rpm`, plus the `podstudio` CLI |
| **Windows 10 / 11** | `.msi` or `-setup.exe`. Not signed yet, so SmartScreen warns you |

You need BlueZ and PipeWire on Linux. For Hyprland and other tiling compositors, see
[docs/hyprland.md](docs/hyprland.md) for window rules, the Waybar module and autostart.

```sh
podstudio status          # JSON for Waybar
podstudio toggle          # open or close the window
podstudio cycle           # next noise control mode
podstudio transparency    # or anc, adaptive, off
podstudio chime left      # play a sound to find a bud
```

## Supported devices

The app only shows what your model supports. Development happens on **AirPods Pro 3**. The
others follow the documented protocol and need confirmation: please send a
[device report](https://github.com/aleixbertranandreu/podstudio/issues/new/choose).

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
| **L2CAP `0x1001`** | `0x0006` | Optical in-ear detection (auto-pause and resume) |
| **L2CAP `0x1001`** | `0x0009` (`0x0D`, `0x1A`, `0x1B`, `0x1C`, `0x1F`, `0x26`, `0x28`, `0x2E`, `0x34`, `0x36`, `0x38`) | Listening Mode, Cycle Mask, One-Bud ANC, Digital Crown, Chime Volume, Adaptive Volume, Conversation Awareness, Auto-ANC Strength, **Pro 3 Off-Mode Unlock (`0x34`)**, Head Gestures (`0x36`), Loud Sound Reduction (`0x38`), Stem Remapping (`0x16`/`0x17`) |
| **L2CAP `0x1001`** | `0x0017` | **Live Head-Tracking IMU stream** (Yaw / Pitch / Roll + 6-DOF OpenTrack UDP bridge `127.0.0.1:4242`) |
| **L2CAP `0x1001`** | `0x001A` | **On-chip device rename** (UTF-8 up to 64 bytes) |
| **L2CAP `0x1001`** | `0x001D` | Hardware model number (`A3064`), real firmware version, serial & device metadata |
| **L2CAP `0x1001`** | `0x004B` | Live Conversation Awareness voice activity alerts |
| **L2CAP `0x1001`** | `0x0053` | Custom Transparency Amplification, Balance, Tone, Ambient NR & Conversation Boost |
| **BLE `0x004C`** | Type `0x07` | Proximity Pairing broadcast (battery in steps of 10%, in-ear flags, lid counter) |

**About broadcasts.** Headphones announce their battery from a random address, so there's
no way to check whose they are. PodStudio only accepts broadcasts from a model you've
paired, close to your computer. Someone with the same model right next to you can still be
mistaken for you while yours are disconnected.

## Building

```sh
cargo test --workspace

# Desktop app. Linux needs the webkit2gtk-4.1 development package.
cd apps/desktop
npm install
npm run tauri dev
```

| Path | |
| --- | --- |
| `crates/podstudio-core` | Models, AAP and BLE codecs, shared state |
| `crates/podstudio-linux` | BlueZ, L2CAP, PipeWire and MPRIS |
| `crates/podstudio-windows` | WinRT Bluetooth, Core Audio and media controls |
| `crates/podstudio-cli` | The `podstudio` command |
| `apps/desktop` | The app (Tauri and React) |
| `drivers/windows-kmdf` | Experimental Windows driver |

[CONTRIBUTING.md](CONTRIBUTING.md) has the interface demo, the checks and what's most
needed.

## Credits

The protocol work builds on the reverse engineering and documentation of
[LibrePods](https://github.com/librepods-org/librepods).

[MIT](LICENSE) licensed. PodStudio isn't affiliated with Apple or Beats. AirPods and Beats
are trademarks of Apple Inc.
