# PodStudio Windows KMDF L2CAP Driver (`PodStudioAAP.sys`)

## Why a KMDF Driver on Windows?

Unlike Linux (where BlueZ exposes raw `AF_BLUETOOTH` / `BTPROTO_L2CAP` sockets directly to user-space), the Windows Bluetooth stack restricts raw L2CAP channels (`PSM 0x1001`, Apple Accessory Protocol) to kernel-mode Bluetooth Profile Drivers using `GUID_BTHDDI_PROFILE_DRIVER_INTERFACE` and `BRB_L2CA_OPEN_CHANNEL`.

PodStudio on Windows supports **two seamless tiers**:
1. **Free / Standard (Zero Driver):** Plug-and-play WinRT BLE Continuity (`0x004C`) + WASAPI + SMTC (L/R/Case battery, open-lid iOS pop-up, ear detection, auto-pause, audio/mic control).
2. **Pro (1-Click Signed KMDF Driver):** Loads `PodStudioAAP.sys`, exposing `\\.\PodStudioAAP` (`GUID_DEVINTERFACE_PODSTUDIO_AAP`) so `podstudio-windows` unlocks full bidirectional AAP control (ANC / Transparency / Adaptive / Off, Conversation Awareness, Rename `0x1A`, Head Tracking IMU `0x17`, Custom Transparency `0x53`).

## IOCTL Contract (`driver.h` <-> `crates/podstudio-windows/src/kmdf_bridge.rs`)

| IOCTL | Code | Purpose |
|---|---|---|
| `IOCTL_PODSTUDIO_GET_STATUS` | `0x80002000` | Returns driver version, L2CAP link state, and RX/TX packet counters |
| `IOCTL_PODSTUDIO_CONNECT_L2CAP` | `0x80002004` | Opens `BRB_L2CA_OPEN_CHANNEL` to `BdAddr` + `PSM 0x1001` |
| `IOCTL_PODSTUDIO_DISCONNECT_L2CAP` | `0x80002008` | Closes active L2CAP channel cleanly |
| `IOCTL_PODSTUDIO_SEND_AAP` | `0x8000200C` | Sends raw AAP frame over `BRB_L2CA_ACL_TRANSFER` |
| `IOCTL_PODSTUDIO_RECV_AAP` | `0x80002010` | Dequeues next inbound AAP frame (or pends asynchronously until RX) |

## Building (Windows 10/11 + WDK)

Built automatically via GitHub Actions (`.github/workflows/windows-driver.yml`) on `windows-latest`, or locally with Visual Studio 2022 + Windows Driver Kit (WDK 10.0.26100+):

```powershell
msbuild PodStudioAAP.vcxproj /p:Configuration=Release /p:Platform=x64
```

## Signing Paths

- **Development / Early Adopters (Test-Signing):**
  ```powershell
  bcdedit /set testsigning on
  pnputil /add-driver PodStudioAAP.inf /install
  ```
- **Commercial Release (PodStudio Pro — 1-Click Install, Secure Boot Enabled):**
  1. Sign `.cab` package with an **EV Code Signing Certificate**.
  2. Submit via **Microsoft Partner Center Hardware Dashboard** (Attestation Signing or HLK WHQL).
  3. Bundle the Microsoft-countersigned `.sys` + `.cat` + `.inf` inside the Tauri `.msi` installer (`pnputil /add-driver ... /install` during elevated install).
