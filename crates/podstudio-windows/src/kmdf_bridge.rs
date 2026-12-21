//! User-mode bridge to the PodStudio KMDF Bluetooth L2CAP Profile Driver (`\\.\PodStudioAAP`).
//!
//! IOCTL numbers and `#[repr(C)]` layouts match `drivers/windows-kmdf/src/driver.h` byte-for-byte.

use podstudio_core::AAP_PSM;

/// Win32 symbolic link exposed by `drivers/windows-kmdf`.
pub const PODSTUDIO_DEVICE_LINK: &str = r"\\.\PodStudioAAP";

/// Device interface GUID string (`{8F4B9A21-7C3E-4D1F-A82E-51C0D94A1001}`).
pub const PODSTUDIO_INTERFACE_GUID: &str = "{8F4B9A21-7C3E-4D1F-A82E-51C0D94A1001}";

// CTL_CODE(0x8000, Function, METHOD_BUFFERED=0, FILE_ANY_ACCESS=0)
pub const IOCTL_PODSTUDIO_GET_STATUS: u32 = 0x8000_2000;
pub const IOCTL_PODSTUDIO_CONNECT_L2CAP: u32 = 0x8000_2004;
pub const IOCTL_PODSTUDIO_DISCONNECT_L2CAP: u32 = 0x8000_2008;
pub const IOCTL_PODSTUDIO_SEND_AAP: u32 = 0x8000_200C;
pub const IOCTL_PODSTUDIO_RECV_AAP: u32 = 0x8000_2010;

/// Input buffer for `IOCTL_PODSTUDIO_CONNECT_L2CAP`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KmdfConnectRequest {
    /// 6-byte Bluetooth MAC address in little-endian (`BTH_ADDR` wire order).
    pub bdaddr: [u8; 6],
    /// L2CAP PSM (`0x1001` for Apple AAP).
    pub psm: u16,
}

impl KmdfConnectRequest {
    pub fn from_mac(mac: &str) -> Option<Self> {
        let parts: Vec<&str> = mac.trim().split(':').collect();
        if parts.len() != 6 {
            return None;
        }
        let mut bdaddr = [0u8; 6];
        for (i, part) in parts.iter().rev().enumerate() {
            bdaddr[i] = u8::from_str_radix(part, 16).ok()?;
        }
        Some(Self {
            bdaddr,
            psm: AAP_PSM,
        })
    }
}

/// Output buffer for `IOCTL_PODSTUDIO_GET_STATUS`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct KmdfDriverStatus {
    pub driver_version_major: u16,
    pub driver_version_minor: u16,
    pub channel_connected: u8,
    pub reserved: [u8; 3],
    pub rx_packets: u32,
    pub tx_packets: u32,
}

/// Check if the PodStudio KMDF L2CAP driver is installed and ready on this Windows machine.
#[cfg(windows)]
pub fn is_kmdf_driver_present() -> bool {
    use windows::core::PCSTR;
    use windows::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileA, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };

    let path = b"\\\\.\\PodStudioAAP\0";
    unsafe {
        let handle = CreateFileA(
            PCSTR(path.as_ptr()),
            0, // Query existence without taking exclusive ownership
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        );
        match handle {
            Ok(h) if h != INVALID_HANDLE_VALUE => {
                let _ = CloseHandle(h);
                true
            }
            _ => false,
        }
    }
}

#[cfg(not(windows))]
pub fn is_kmdf_driver_present() -> bool {
    false
}

/// User-mode handle wrapper to open, send, and receive AAP frames through `\\.\PodStudioAAP`.
#[cfg(windows)]
pub struct KmdfL2capChannel {
    handle: windows::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
unsafe impl Send for KmdfL2capChannel {}
#[cfg(windows)]
unsafe impl Sync for KmdfL2capChannel {}

#[cfg(windows)]
impl KmdfL2capChannel {
    pub fn open() -> Result<Self, String> {
        use windows::core::PCSTR;
        use windows::Win32::Storage::FileSystem::{
            CreateFileA, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
            FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
        };
        let path = b"\\\\.\\PodStudioAAP\0";
        let handle = unsafe {
            CreateFileA(
                PCSTR(path.as_ptr()),
                (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
            .map_err(|e| format!("Failed to open PodStudio KMDF driver: {e}"))?
        };
        Ok(Self { handle })
    }

    pub fn connect(&self, mac: &str) -> Result<(), String> {
        use windows::Win32::System::IO::DeviceIoControl;
        let req = KmdfConnectRequest::from_mac(mac).ok_or("Invalid MAC address")?;
        let mut bytes_ret = 0u32;
        unsafe {
            DeviceIoControl(
                self.handle,
                IOCTL_PODSTUDIO_CONNECT_L2CAP,
                Some((&req as *const KmdfConnectRequest).cast()),
                std::mem::size_of::<KmdfConnectRequest>() as u32,
                None,
                0,
                Some(&mut bytes_ret),
                None,
            )
            .map_err(|e| format!("KMDF L2CAP connect failed: {e}"))
        }
    }

    pub fn send_aap(&self, pkt: &[u8]) -> Result<(), String> {
        use windows::Win32::System::IO::DeviceIoControl;
        let mut bytes_ret = 0u32;
        unsafe {
            DeviceIoControl(
                self.handle,
                IOCTL_PODSTUDIO_SEND_AAP,
                Some(pkt.as_ptr().cast()),
                pkt.len() as u32,
                None,
                0,
                Some(&mut bytes_ret),
                None,
            )
            .map_err(|e| format!("KMDF send failed: {e}"))
        }
    }

    pub fn recv_aap(&self, buf: &mut [u8]) -> Result<usize, String> {
        use windows::Win32::System::IO::DeviceIoControl;
        let mut bytes_ret = 0u32;
        unsafe {
            DeviceIoControl(
                self.handle,
                IOCTL_PODSTUDIO_RECV_AAP,
                None,
                0,
                Some(buf.as_mut_ptr().cast()),
                buf.len() as u32,
                Some(&mut bytes_ret),
                None,
            )
            .map_err(|e| format!("KMDF recv failed: {e}"))?;
        }
        Ok(bytes_ret as usize)
    }

    pub fn disconnect(&self) {
        use windows::Win32::System::IO::DeviceIoControl;
        let mut bytes_ret = 0u32;
        unsafe {
            let _ = DeviceIoControl(
                self.handle,
                IOCTL_PODSTUDIO_DISCONNECT_L2CAP,
                None,
                0,
                None,
                0,
                Some(&mut bytes_ret),
                None,
            );
        }
    }
}

#[cfg(windows)]
impl Drop for KmdfL2capChannel {
    fn drop(&mut self) {
        self.disconnect();
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_kmdf_connect_request_layout() {
        let req = KmdfConnectRequest::from_mac("AA:BB:CC:DD:EE:FF").unwrap();
        assert_eq!(req.bdaddr, [0xFF, 0xEE, 0xDD, 0xCC, 0xBB, 0xAA]);
        assert_eq!(req.psm, 0x1001);
        assert_eq!(std::mem::size_of::<KmdfConnectRequest>(), 8);
        assert_eq!(std::mem::size_of::<KmdfDriverStatus>(), 16);
    }
}
