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

            // Aligned for the structure at its start, which a Vec<u8> isn't.
            let mut buf = vec![0u64; (required as usize).div_ceil(8)];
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

/// What Windows says of the channel that the driver is for, if there are headphones here with one:
/// 0, or the number that Device Manager shows.
#[cfg(windows)]
pub fn problem() -> Option<u32> {
    use windows::core::w;
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_Get_DevNode_Status, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo,
        SetupDiGetClassDevsW, SetupDiGetDeviceInstanceIdW, CM_DEVNODE_STATUS_FLAGS, CM_PROB,
        CR_SUCCESS, DIGCF_ALLCLASSES, DIGCF_PRESENT, SP_DEVINFO_DATA,
    };
    /// As in `PodStudioAAP.inf`.
    const CHANNEL: &str = "74EC2172-0BAD-4D01-8F77-997B2BE0722A";
    let mut found = None;
    unsafe {
        let list =
            SetupDiGetClassDevsW(None, w!("BTHENUM"), None, DIGCF_ALLCLASSES | DIGCF_PRESENT).ok()?;
        for index in 0.. {
            let mut device = SP_DEVINFO_DATA {
                cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32,
                ..Default::default()
            };
            if SetupDiEnumDeviceInfo(list, index, &mut device).is_err() {
                break;
            }
            let (mut id, mut len) = ([0u16; 256], 0u32);
            let named = SetupDiGetDeviceInstanceIdW(list, &device, Some(&mut id), Some(&mut len));
            let id = String::from_utf16_lossy(&id[..(len as usize).min(id.len())]);
            if named.is_err() || !id.to_ascii_uppercase().contains(CHANNEL) {
                continue;
            }
            let (mut status, mut problem) = (CM_DEVNODE_STATUS_FLAGS::default(), CM_PROB::default());
            if CM_Get_DevNode_Status(&mut status, &mut problem, device.DevInst, 0) == CR_SUCCESS {
                found = Some(found.unwrap_or(0).max(problem.0));
            }
        }
        let _ = SetupDiDestroyDeviceInfoList(list);
    }
    found
}

#[cfg(not(windows))]
pub fn problem() -> Option<u32> {
    None
}

#[cfg(not(windows))]
pub fn enumerate_device_interfaces() -> Vec<String> {
    Vec::new()
}

/// The driver's interface for the headphones with this address. Their path has it in it.
pub fn find_device_path_for_mac(mac: &str) -> Option<String> {
    enumerate_device_interfaces()
        .into_iter()
        .find(|path| crate::audio::matches_mac_in_string(path, mac))
}

/// Whether the driver is running for these headphones.
pub fn is_driver_on(mac: &str) -> bool {
    find_device_path_for_mac(mac).is_some()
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
            .ok_or("The PodStudio driver isn't running for these headphones")?;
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
            .map_err(|e| format!("Couldn't open the PodStudio driver: {e}"))?
        };
        Ok(Self { handle })
    }

    /// Runs an IOCTL, and gives up after `timeout_ms`. It only returns once Windows is done
    /// with the buffers.
    fn ioctl_overlapped(
        &self,
        code: u32,
        in_buf: Option<&[u8]>,
        out_buf: Option<&mut [u8]>,
        timeout_ms: u32,
    ) -> Result<usize, IoctlError> {
        use windows::core::HRESULT;
        use windows::Win32::Foundation::{
            CloseHandle, ERROR_IO_PENDING, ERROR_OPERATION_ABORTED, WAIT_OBJECT_0,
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
            let (in_ptr, in_len) = match in_buf {
                Some(b) => (Some(b.as_ptr().cast()), b.len() as u32),
                None => (None, 0),
            };
            let (out_ptr, out_len) = match out_buf {
                Some(b) => (Some(b.as_mut_ptr().cast()), b.len() as u32),
                None => (None, 0),
            };
            let started = DeviceIoControl(
                self.handle, code, in_ptr, in_len, out_ptr, out_len, None, Some(&mut ov),
            );

            let result = match started {
                Err(err) if err.code() != HRESULT::from_win32(ERROR_IO_PENDING.0) => Err(err),
                _ => {
                    let in_time = WaitForSingleObject(event, timeout_ms) == WAIT_OBJECT_0;
                    if !in_time {
                        let _ = CancelIoEx(self.handle, Some(&ov));
                    }
                    // Waits for the cancelled ones too: until then, the driver has the buffers.
                    // One may have finished in the meantime, and then it counts.
                    let mut bytes = 0u32;
                    match GetOverlappedResult(self.handle, &ov, &mut bytes, true) {
                        Ok(()) => Ok(bytes as usize),
                        Err(_) if !in_time => {
                            let _ = CloseHandle(event);
                            return Err(IoctlError::TimedOut);
                        }
                        Err(err) => Err(err),
                    }
                }
            };
            let _ = CloseHandle(event);
            result.map_err(|err| {
                if err.code() == HRESULT::from_win32(ERROR_OPERATION_ABORTED.0) {
                    IoctlError::Cancelled
                } else {
                    IoctlError::Other(err.message())
                }
            })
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
            .map_err(|e| format!("The headphones didn't accept the connection: {e}"))
    }

    pub fn send_aap(&self, pkt: &[u8]) -> Result<(), String> {
        self.ioctl_overlapped(IOCTL_PODSTUDIO_SEND_AAP, Some(pkt), None, 4_000)
            .map(|_| ())
            .map_err(|e| format!("Couldn't send to the headphones: {e}"))
    }

    pub fn recv_aap(&self, buf: &mut [u8], timeout_ms: u32) -> Result<usize, IoctlError> {
        self.ioctl_overlapped(IOCTL_PODSTUDIO_RECV_AAP, None, Some(buf), timeout_ms)
    }

    /// Closes the channel. The driver wakes whoever is receiving.
    pub fn disconnect(&self) {
        let _ = self.ioctl_overlapped(IOCTL_PODSTUDIO_DISCONNECT_L2CAP, None, None, 2_000);
    }
}

#[cfg(windows)]
impl crate::l2cap::Channel for KmdfL2capChannel {
    fn send(&self, pkt: &[u8]) -> Result<(), String> {
        self.send_aap(pkt)
    }
    fn recv(&self, buf: &mut [u8], timeout: std::time::Duration) -> Result<usize, IoctlError> {
        self.recv_aap(buf, timeout.as_millis() as u32)
    }
    fn close(&self) {
        self.disconnect();
    }
}

#[derive(Debug, Clone)]
pub enum IoctlError {
    TimedOut,
    Cancelled,
    Other(String),
}

impl std::fmt::Display for IoctlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::TimedOut => "no answer",
            Self::Cancelled => "cancelled",
            Self::Other(why) => why,
        })
    }
}

#[cfg(windows)]
impl Drop for KmdfL2capChannel {
    fn drop(&mut self) {
        // The driver closes the channel with its handle.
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
