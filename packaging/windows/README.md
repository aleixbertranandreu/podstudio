# PodStudio for Windows 10 / 11 (x64)

## What's Inside the Windows Package

| File | Role |
|---|---|
| `podstudio.exe` | Ultra-lightweight native Win32 tray daemon (~6–10 MB RAM) + Named Pipe CLI (`podstudio anc`, `podstudio cycle`, `podstudio toggle`, `podstudio watch`) + global hotkeys |
| `podstudio-desktop.exe` | Ephemeral Tauri v2 + WebView2 popover & open-lid pop-up (launched on demand, exits cleanly after hiding) |
| `driver/PodStudioAAP.sys` + `.inf` + `.cat` | Hardened multi-PSM (`0x1001` AAP & `0x001F` ATT) KMDF Bluetooth L2CAP driver (Test-Signed) |
| `apo/PodStudioAPO.dll` | Pure-Rust Windows Core Audio Processing Object running KEMAR HRTF Spatial Audio + 5-band EQ exclusively on your headphones |
| `podstudio-sdp-poc.exe` | Phase 3 R&D PoC to test registering Apple SDP DeviceID (`0x004C`) and probing ATT `PSM 0x001F` |
| `scripts/install-driver.ps1` & `install-apo.ps1` | 1-click UAC installation/uninstall scripts (also triggered directly from Settings → More Settings → Windows Components) |

## Quick Start

1. Extract the Windows bundle ZIP and run:
   ```powershell
   .\install.ps1
   ```
   This works **immediately with zero drivers** (battery, open-lid pop-up, connect/disconnect, connect-on-wear, WASAPI volume/mic/default output, 3s Mic Test, SMTC auto-pause, Toast notifications, CLI, global hotkeys).

2. **Unlock Full AAP Control (ANC, Adaptive, Conversation Awareness, Rename, Heart Rate, Head Tracking) + Spatial Audio & EQ:**
   - Open **Settings → More Settings → Windows Components** and click **Install** on both **AAP Driver** and **Spatial Audio & EQ**, OR run:
     ```powershell
     .\install.ps1 -WithDriver -WithApo
     ```
   - Because PodStudio is free & open source without a paid EV certificate, enable Test-Signing once (the script prompts you automatically):
     ```powershell
     bcdedit /set testsigning on
     ```
     Then reboot once.

## Phase 3 R&D PoC: Testing Apple SDP DeviceID (`0x004C`) on Windows

To check whether your Windows Bluetooth stack permits announcing Apple's PnP/DID (`0x004C`) for iPhone Hand-over and Custom Transparency:

```powershell
# Terminal 1: register SDP DID 0x004C
.\podstudio-sdp-poc.exe

# Re-pair your AirPods in Windows Bluetooth Settings while Terminal 1 stays open.
# Terminal 2 (with PodStudioAAP.sys installed): probe Custom Transparency (ATT PSM 0x001F, handle 0x0018)
.\podstudio-sdp-poc.exe --probe-att AA:BB:CC:DD:EE:FF
```
