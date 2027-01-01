//! PodStudio's side of Windows 10 and 11.
//!
//! It works in two steps. On its own: battery and pop-up from the headphones' broadcasts,
//! connection, sound, microphone, media and notifications. With two optional parts that go
//! inside Windows, everything else: the driver in `drivers/windows-kmdf` for what's asked of the
//! headphones, and the component in `drivers/windows-apo` for Spatial Audio and the equalizer.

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
#[cfg(windows)]
mod security;
pub mod service;
#[cfg(windows)]
pub mod setup;
pub mod smtc;
pub mod sound;

pub use kmdf_bridge::{
    IoctlError, KmdfConnectRequest, KmdfDriverStatus, IOCTL_PODSTUDIO_CONNECT_L2CAP,
    IOCTL_PODSTUDIO_DISCONNECT_L2CAP, IOCTL_PODSTUDIO_GET_STATUS, IOCTL_PODSTUDIO_RECV_AAP,
    IOCTL_PODSTUDIO_SEND_AAP, PODSTUDIO_AAP_MTU,
};
pub use service::{PodStudioWinEvent, WindowsPodStudioService};
