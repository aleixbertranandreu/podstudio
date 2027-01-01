//! Full native Windows 10/11 backend for PodStudio v3.3+.
//!
//! Operates in two seamless tiers:
//! 1. **Zero-Driver Mode**: WinRT Bluetooth device enumeration + connect/disconnect,
//!    WinRT BLE Continuity (`0x004C`) + proximity keys + open-lid pop-up + connect-on-wear,
//!    complete WASAPI output/mic control + `IPolicyConfig` + 3s Mic Test, SMTC auto-pause,
//!    Windows Toast notifications, Named Pipe IPC (`\\.\pipe\podstudio`), and autostart.
//! 2. **Full AAP + DSP Mode (`PodStudioAAP.sys` + `PodStudioAPO.dll`)**:
//!    Automatically upgrades when the KMDF L2CAP driver is active for full bidirectional
//!    AAP control (ANC / Transparency / Adaptive / Off, Conversation Awareness, Rename,
//!    Heart Rate, Head Tracking IMU + OpenTrack) and Spatial Audio + 5-band EQ via shared memory.

pub mod appearance;
pub mod audio;
pub mod ble;
pub mod components;
pub mod config;
pub mod devices;
pub mod ipc;
pub mod keys;
pub mod kmdf_bridge;
pub mod l2cap;
pub mod notify;
pub mod service;
pub mod smtc;
pub mod sound;

pub use kmdf_bridge::{
    IoctlError, KmdfConnectRequest, KmdfDriverStatus, IOCTL_PODSTUDIO_CONNECT_L2CAP,
    IOCTL_PODSTUDIO_DISCONNECT_L2CAP, IOCTL_PODSTUDIO_GET_STATUS, IOCTL_PODSTUDIO_RECV_AAP,
    IOCTL_PODSTUDIO_SEND_AAP, PODSTUDIO_AAP_MTU, PODSTUDIO_DEVICE_LINK,
};
pub use service::{PodStudioWinEvent, WindowsPodStudioService};
