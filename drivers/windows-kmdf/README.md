# PodStudio Windows KMDF L2CAP Driver (`PodStudioAAP.sys`)

## Why a KMDF Driver on Windows?

Unlike Linux (where BlueZ exposes raw `AF_BLUETOOTH` / `BTPROTO_L2CAP` sockets directly to user-space), the Windows Bluetooth stack restricts raw L2CAP channels (`PSM 0x1001`, Apple Accessory Protocol) to kernel-mode Bluetooth Profile Drivers using `GUID_BTHDDI_PROFILE_DRIVER_INTERFACE` and `BRB_L2CA_OPEN_CHANNEL`.

> **Experimental.** The driver builds in CI, but it hasn't been tested with headphones and
> the app doesn't use it yet. `crates/podstudio-windows/src/kmdf_bridge.rs` has the client side.
> It isn't part of any release.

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

## Loading it

Windows only loads kernel drivers signed by Microsoft. For development, on a machine or
virtual machine you can afford to break, with Secure Boot off:

```powershell
bcdedit /set testsigning on
pnputil /add-driver PodStudioAAP.inf /install
```

Turn it back off with `bcdedit /set testsigning off`. A public release would need an EV
certificate and attestation signing through Microsoft Partner Center.
