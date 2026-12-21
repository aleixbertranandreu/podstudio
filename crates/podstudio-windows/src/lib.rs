//! `podstudio-windows` — Native Windows 10/11 backend for PodStudio v2.
//!
//! Operates in two automatic modes:
//! 1. **Standard (Driverless) Mode**: Uses WinRT `BluetoothLEAdvertisementWatcher` (Apple
//!    Continuity `0x004C` BLE), Windows Core Audio (WASAPI), and SMTC media control for
//!    instant plug-and-play battery, open-lid pop-ups, ear detection, auto-pause, and volume/mic.
//! 2. **Pro Full AAP Mode (KMDF Driver)**: Automatically detects `\\.\PodStudioAAP`
//!    (`drivers/windows-kmdf`) and upgrades to full L2CAP `PSM 0x1001` bidirectional AAP control
//!    (Noise Cancellation, Transparency, Adaptive, Conversation Awareness, Rename, Head Tracking IMU).

pub mod appearance;
pub mod audio;
pub mod ble;
pub mod config;
pub mod kmdf_bridge;
pub mod service;
pub mod smtc;

pub use kmdf_bridge::{
    KmdfConnectRequest, KmdfDriverStatus, IOCTL_PODSTUDIO_CONNECT_L2CAP,
    IOCTL_PODSTUDIO_DISCONNECT_L2CAP, IOCTL_PODSTUDIO_GET_STATUS, IOCTL_PODSTUDIO_RECV_AAP,
    IOCTL_PODSTUDIO_SEND_AAP, PODSTUDIO_DEVICE_LINK,
};
pub use service::{PodStudioWinEvent, WindowsPodStudioService};
