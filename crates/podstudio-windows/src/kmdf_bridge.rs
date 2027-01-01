//! User-mode overlapped bridge to the PodStudio KMDF Bluetooth L2CAP Profile Driver (`PodStudioAAP.sys`).
//!
//! IOCTL numbers and `#[repr(C)]` layouts match `drivers/windows-kmdf/src/driver.h` byte-for-byte.
//!
//! Key guarantees:
//! - Enumerates per-device interfaces via `GUID_DEVINTERFACE_PODSTUDIO_AAP` (works with multiple paired AirPods/Beats).
//! - Opens handles with `FILE_FLAG_OVERLAPPED` so concurrent `SEND` and blocking `RECV` never deadlock.
//! - Supports arbitrary L2CAP PSMs (`0x1001` for AAP with 2048-byte MTU for Heart Rate, and `0x001F` for ATT).
//! - Clean cancellation via `CancelIoEx` on disconnect/shutdown.

use podstudio_core::AAP_PSM;

/// Legacy fallback Win32 symbolic link.
pub const PODSTUDIO_DEVICE_LINK: &str = r"\\.\PodStudioAAP";

/// Device interface GUID (`{8F4B9A21-7C3E-4D1F-A82E-51C0D94A1001}`).
pub const PODSTUDIO_INTERFACE_GUID: &str = "{8F4B9A21-7C3E-4D1F-A82E-51C0D94A1001}";

// CTL_CODE(0x8000, Function, METHOD_BUFFERED=0, FILE_ANY_ACCESS=0)
pub const IOCTL_PODSTUDIO_GET_STATUS: u32 = 0x8000_2000;
pub const IOCTL_PODSTUDIO_CONNECT_L2CAP: u32 = 0x8000_2004;
pub const IOCTL_PODSTUDIO_DISCONNECT_L2CAP: u32 = 0x8000_2008;
pub const IOCTL_PODSTUDIO_SEND_AAP: u32 = 0x8000_200C;
pub const IOCTL_PODSTUDIO_RECV_AAP: u32 = 0x8000_2010;

/// Default L2CAP inbound MTU requested for AAP (required for 900+ byte Heart Rate descriptors).
pub const PODSTUDIO_AAP_MTU: u16 = 2048;

/// Input buffer for `IOCTL_PODSTUDIO_CONNECT_L2CAP`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KmdfConnectRequest {
    /// 6-byte Bluetooth MAC address in little-endian (`BTH_ADDR` wire order).
    pub bdaddr: [u8; 6],
    /// L2CAP PSM (`0x1001` for Apple AAP, `0x001F` for Classic ATT).
    pub psm: u16,
    /// Preferred inbound MTU (`0` = default 2048).
    pub mtu: u16,
    pub reserved: u16,
}

impl KmdfConnectRequest {
    pub fn from_mac(mac: &str) -> Option<Self> {
        Self::from_mac_psm(mac, AAP_PSM, PODSTUDIO_AAP_MTU)
    }

    pub fn from_mac_psm(mac: &str, psm: u16, mtu: u16) -> Option<Self> {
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
            psm,
            mtu,
            reserved: 0,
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

/// Lists all active `GUID_DEVINTERFACE_PODSTUDIO_AAP` device paths on this machine.
#[cfg(windows)]
pub fn enumerate_device_interfaces() -> Vec<String> {
    use windows::core::GUID;
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
        SetupDiGetDeviceInterfaceDetailW, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT,
        SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W,
    };

    const IFACE_GUID: GUID = GUID::from_u128(0x8f4b9a21_7c3e_4d1f_a82e_51c0d94a1001);
    let mut paths = Vec::new();

    unsafe {
        let Ok(info_set) = SetupDiGetClassDevsW(
            Some(&IFACE_GUID),
            None,
            None,
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        ) else {
            return paths;
        };

        let mut index = 0u32;
        loop {
            let mut if_data = SP_DEVICE_INTERFACE_DATA {
                cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
                ..Default::default()
            };
            if SetupDiEnumDeviceInterfaces(info_set, None, &IFACE_GUID, index, &mut if_data)
                .is_err()
            {
                break;
            }
            index += 1;

            let mut required = 0u32;
            let _ = SetupDiGetDeviceInterfaceDetailW(
                info_set,
                &if_data,
                None,
                0,
                Some(&mut required),
                None,
            );
            if required == 0 {
                continue;
            }

            let mut buf = vec![0u8; required as usize];
            let detail = buf.as_mut_ptr().cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
            (*detail).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(
                info_set,
                &if_data,
                Some(detail),
                required,
                None,
                None,
            )
            .is_ok()
            {
                let str_ptr = std::ptr::addr_of!((*detail).DevicePath).cast::<u16>();
                let mut len = 0usize;
                while *str_ptr.add(len) != 0 {
                    len += 1;
                }
                let path = String::from_utf16_lossy(std::slice::from_raw_parts(str_ptr, len));
                if !path.is_empty() {
                    paths.push(path);
                }
            }
        }

        let _ = SetupDiDestroyDeviceInfoList(info_set);
    }

    paths
}

#[cfg(not(windows))]
pub fn enumerate_device_interfaces() -> Vec<String> {
    Vec::new()
}

/// Selects the best matching KMDF device interface path for `mac` (or the first available one).
#[cfg(windows)]
pub fn find_device_path_for_mac(mac: &str) -> Option<String> {
    let paths = enumerate_device_interfaces();
    let mac_hex: String = mac
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .collect::<String>()
        .to_ascii_lowercase();
    if mac_hex.len() == 12 {
        if let Some(exact) = paths
            .iter()
            .find(|p| p.to_ascii_lowercase().contains(&mac_hex))
        {
            return Some(exact.clone());
        }
    }
    paths.into_iter().next()
}

/// Check if the PodStudio KMDF L2CAP driver is installed and has an active device interface.
#[cfg(windows)]
pub fn is_kmdf_driver_present() -> bool {
    if !enumerate_device_interfaces().is_empty() {
        return true;
    }
    use windows::core::HSTRING;
    use windows::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };

    let path = HSTRING::from(PODSTUDIO_DEVICE_LINK);
    unsafe {
        match CreateFileW(
            &path,
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        ) {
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

/// Overlapped user-mode handle to a single L2CAP channel through `PodStudioAAP.sys`.
/// Each opened handle corresponds to one `WDFFILEOBJECT` channel in kernel mode,
/// allowing concurrent TX and blocking RX without deadlocks and automatic cleanup on drop.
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
    /// Opens the KMDF driver device interface matching `mac` (with `FILE_FLAG_OVERLAPPED`).
    pub fn open_for_mac(mac: &str) -> Result<Self, String> {
        use windows::core::HSTRING;
        use windows::Win32::Storage::FileSystem::{
            CreateFileW, FILE_FLAG_OVERLAPPED, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
            FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
        };

        let target = find_device_path_for_mac(mac)
            .unwrap_or_else(|| PODSTUDIO_DEVICE_LINK.to_string());
        let path = HSTRING::from(target);
        let handle = unsafe {
            CreateFileW(
                &path,
                (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                None,
            )
            .map_err(|e| format!("Failed to open PodStudio KMDF driver: {e}"))?
        };
        Ok(Self { handle })
    }

    pub fn open() -> Result<Self, String> {
        Self::open_for_mac("")
    }

    /// Executes an overlapped `DeviceIoControl` with an optional wait timeout (ms).
    /// Returns `Ok(bytes_transferred)` or `Err(TimedOut / error string)`.
    fn ioctl_overlapped(
        &self,
        code: u32,
        in_buf: Option<&[u8]>,
        out_buf: Option<&mut [u8]>,
        timeout_ms: u32,
    ) -> Result<usize, IoctlError> {
        use windows::Win32::Foundation::{
            CloseHandle, GetLastError, ERROR_IO_PENDING, ERROR_OPERATION_ABORTED, WAIT_OBJECT_0,
            WAIT_TIMEOUT,
        };
        use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
        use windows::Win32::System::IO::{
            CancelIoEx, DeviceIoControl, GetOverlappedResult, OVERLAPPED,
        };

        unsafe {
            let event = CreateEventW(None, true, false, None)
                .map_err(|e| IoctlError::Other(e.to_string()))?;
            let mut ov = OVERLAPPED {
                hEvent: event,
                ..Default::default()
            };
            let mut bytes = 0u32;
            let (in_ptr, in_len) = match in_buf {
                Some(b) => (Some(b.as_ptr().cast()), b.len() as u32),
                None => (None, 0),
            };
            let (out_ptr, out_len) = match out_buf {
                Some(b) => (Some(b.as_mut_ptr().cast()), b.len() as u32),
                None => (None, 0),
            };

            let res = DeviceIoControl(
                self.handle,
                code,
                in_ptr,
                in_len,
                out_ptr,
                out_len,
                Some(&mut bytes),
                Some(&mut ov),
            );

            let final_res = match res {
                Ok(()) => Ok(bytes as usize),
                Err(err) => {
                    if GetLastError() == ERROR_IO_PENDING {
                        let wait = WaitForSingleObject(event, timeout_ms);
                        if wait == WAIT_OBJECT_0 {
                            match GetOverlappedResult(self.handle, &ov, &mut bytes, false) {
                                Ok(()) => Ok(bytes as usize),
                                Err(e) => {
                                    if GetLastError() == ERROR_OPERATION_ABORTED {
                                        Err(IoctlError::Cancelled)
                                    } else {
                                        Err(IoctlError::Other(e.to_string()))
                                    }
                                }
                            }
                        } else if wait == WAIT_TIMEOUT {
                            let _ = CancelIoEx(self.handle, Some(&ov));
                            let _ = GetOverlappedResult(self.handle, &ov, &mut bytes, true);
                            Err(IoctlError::TimedOut)
                        } else {
                            let _ = CancelIoEx(self.handle, Some(&ov));
                            Err(IoctlError::Cancelled)
                        }
                    } else if GetLastError() == ERROR_OPERATION_ABORTED {
                        Err(IoctlError::Cancelled)
                    } else {
                        Err(IoctlError::Other(err.to_string()))
                    }
                }
            };

            let _ = CloseHandle(event);
            final_res
        }
    }

    pub fn connect(&self, mac: &str) -> Result<(), String> {
        self.connect_psm(mac, AAP_PSM, PODSTUDIO_AAP_MTU)
    }

    pub fn connect_psm(&self, mac: &str, psm: u16, mtu: u16) -> Result<(), String> {
        let req = KmdfConnectRequest::from_mac_psm(mac, psm, mtu).ok_or("Invalid MAC address")?;
        let bytes = unsafe {
            std::slice::from_raw_parts(
                (&req as *const KmdfConnectRequest).cast::<u8>(),
                std::mem::size_of::<KmdfConnectRequest>(),
            )
        };
        self.ioctl_overlapped(IOCTL_PODSTUDIO_CONNECT_L2CAP, Some(bytes), None, 6_000)
            .map(|_| ())
            .map_err(|e| format!("KMDF L2CAP connect failed: {e:?}"))
    }

    pub fn send_aap(&self, pkt: &[u8]) -> Result<(), String> {
        self.ioctl_overlapped(IOCTL_PODSTUDIO_SEND_AAP, Some(pkt), None, 4_000)
            .map(|_| ())
            .map_err(|e| format!("KMDF send failed: {e:?}"))
    }

    pub fn recv_aap(&self, buf: &mut [u8], timeout_ms: u32) -> Result<usize, IoctlError> {
        self.ioctl_overlapped(IOCTL_PODSTUDIO_RECV_AAP, None, Some(buf), timeout_ms)
    }

    pub fn cancel_pending(&self) {
        use windows::Win32::System::IO::CancelIoEx;
        unsafe {
            let _ = CancelIoEx(self.handle, None);
        }
    }

    pub fn disconnect(&self) {
        self.cancel_pending();
        let _ = self.ioctl_overlapped(IOCTL_PODSTUDIO_DISCONNECT_L2CAP, None, None, 2_000);
    }
}

#[derive(Debug, Clone)]
pub enum IoctlError {
    TimedOut,
    Cancelled,
    Other(String),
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
        assert_eq!(req.mtu, 2048);
        assert_eq!(std::mem::size_of::<KmdfConnectRequest>(), 12);
        assert_eq!(std::mem::size_of::<KmdfDriverStatus>(), 16);
    }
}
