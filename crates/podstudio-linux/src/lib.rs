//! `podstudio-linux` — Native zero-polling Linux backend using BlueZ D-Bus (`zbus`),
//! Linux `AF_BLUETOOTH` L2CAP (`PSM 0x1001`), Apple BLE Continuity `0x004C` discovery,
//! MPRIS2 media orchestration, and PipeWire audio control.

#[cfg(target_os = "linux")]
pub mod appearance;
#[cfg(target_os = "linux")]
pub mod att;
#[cfg(target_os = "linux")]
pub mod attention;
#[cfg(target_os = "linux")]
pub mod audio;
#[cfg(target_os = "linux")]
pub mod away;
#[cfg(target_os = "linux")]
pub mod bluez;
#[cfg(target_os = "linux")]
pub mod config;
#[cfg(target_os = "linux")]
pub mod eq;
#[cfg(target_os = "linux")]
pub mod keys;
#[cfg(target_os = "linux")]
pub mod l2cap;
#[cfg(target_os = "linux")]
pub mod mic;
#[cfg(target_os = "linux")]
pub mod mpris;
#[cfg(target_os = "linux")]
pub mod panels;
#[cfg(target_os = "linux")]
pub mod returning;
#[cfg(target_os = "linux")]
pub mod service;
#[cfg(target_os = "linux")]
pub mod spatial;
#[cfg(target_os = "linux")]
pub mod system_battery;

#[cfg(target_os = "linux")]
pub use service::{LinuxPodStudioService, MicTestProgress, PodStudioEvent};

/// Returns to the system the memory this process freed but keeps for later.
#[cfg(target_os = "linux")]
pub fn release_memory() {
    #[cfg(target_env = "gnu")]
    unsafe {
        libc::malloc_trim(0);
    }
}
