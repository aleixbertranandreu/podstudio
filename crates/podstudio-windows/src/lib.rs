//! Windows 10/11 backend (beta).
//!
//! Battery, ear detection and the open-lid pop-up come from Bluetooth LE
//! broadcasts (WinRT); volume from Core Audio; pause and resume from the system
//! media controls. `kmdf_bridge` is the client for the experimental driver in
//! `drivers/windows-kmdf` and isn't used by the service yet.

pub mod appearance;
pub mod audio;
pub mod ble;
pub mod config;
pub mod devices;
pub mod kmdf_bridge;
pub mod service;
pub mod smtc;

pub use kmdf_bridge::{
    KmdfConnectRequest, KmdfDriverStatus, IOCTL_PODSTUDIO_CONNECT_L2CAP,
    IOCTL_PODSTUDIO_DISCONNECT_L2CAP, IOCTL_PODSTUDIO_GET_STATUS, IOCTL_PODSTUDIO_RECV_AAP,
    IOCTL_PODSTUDIO_SEND_AAP, PODSTUDIO_DEVICE_LINK,
};
pub use service::{PodStudioWinEvent, WindowsPodStudioService};
