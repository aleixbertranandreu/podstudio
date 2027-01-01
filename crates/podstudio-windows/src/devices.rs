//! Paired AirPods and Beats on Windows: WinRT enumeration, BTHENUM VID/PID extraction,
//! real-time connection watcher, and Bluetooth Classic connect / disconnect.

use podstudio_core::BTDevice;

/// Parses a `AA:BB:CC:DD:EE:FF` MAC string into the 48-bit Windows `BTH_ADDR` (`u64`).
pub fn parse_mac_u64(mac: &str) -> Option<u64> {
    let parts: Vec<&str> = mac.trim().split(':').collect();
    if parts.len() != 6 {
        return None;
    }
    let mut addr = 0u64;
    for part in parts {
        let byte = u8::from_str_radix(part, 16).ok()?;
        addr = (addr << 8) | u64::from(byte);
    }
    Some(addr)
}

/// Reads the product id and address out of a BTHENUM key and its subkey:
/// `{0000110b-…}_VID&0001004c_PID&2027` and `7&2b4c&0&AABBCCDDEEFF_C00000000`.
#[cfg_attr(not(windows), allow(dead_code))]
fn parse_bthenum(service: &str, instance: &str) -> Option<(String, String)> {
    let service = service.to_ascii_lowercase();
    if !service.contains("_vid&0001004c") {
        return None;
    }
    let pid = service.split_once("_pid&")?.1.get(..4)?;
    let hex = instance.rsplit('&').next()?.split('_').next()?;
    if hex.len() != 12 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mac: Vec<&str> = (0..6).filter_map(|i| hex.get(i * 2..i * 2 + 2)).collect();
    Some((mac.join(":").to_ascii_uppercase(), format!("0x{pid}")))
}

#[cfg(windows)]
mod registry {
    use std::collections::HashMap;
    use windows::core::{HSTRING, PWSTR};
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ,
    };

    fn subkeys(path: &str) -> Vec<String> {
        let mut key = HKEY::default();
        let mut names = Vec::new();
        unsafe {
            let path = HSTRING::from(path);
            if RegOpenKeyExW(HKEY_LOCAL_MACHINE, &path, 0, KEY_READ, &mut key) != ERROR_SUCCESS {
                return names;
            }
            for index in 0.. {
                let mut buf = [0u16; 256];
                let mut len = buf.len() as u32;
                let rc = RegEnumKeyExW(
                    key,
                    index,
                    PWSTR(buf.as_mut_ptr()),
                    &mut len,
                    None,
                    PWSTR::null(),
                    None,
                    None,
                );
                if rc != ERROR_SUCCESS {
                    break;
                }
                names.push(String::from_utf16_lossy(&buf[..len as usize]));
            }
            let _ = RegCloseKey(key);
        }
        names
    }

    /// Bluetooth address → product id, for Apple and Beats devices.
    pub fn product_ids() -> HashMap<String, String> {
        const ROOT: &str = r"SYSTEM\CurrentControlSet\Enum\BTHENUM";
        subkeys(ROOT)
            .iter()
            .flat_map(|service| {
                subkeys(&format!(r"{ROOT}\{service}"))
                    .into_iter()
                    .filter_map(|instance| super::parse_bthenum(service, &instance))
                    .collect::<Vec<_>>()
            })
            .collect()
    }
}

/// Paired AirPods and Beats, connected ones first.
#[cfg(windows)]
pub fn list_paired_devices() -> windows::core::Result<Vec<BTDevice>> {
    use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice};
    use windows::Devices::Enumeration::DeviceInformation;

    let products = registry::product_ids();
    let selector = BluetoothDevice::GetDeviceSelectorFromPairingState(true)?;
    let mut devices = Vec::new();
    for info in DeviceInformation::FindAllAsyncAqsFilter(&selector)?.get()? {
        let Ok(bt) = info
            .Id()
            .and_then(|id| BluetoothDevice::FromIdAsync(&id))
            .and_then(|op| op.get())
        else {
            continue;
        };
        let addr = bt.BluetoothAddress()?;
        let mac = (0..6)
            .rev()
            .map(|i| format!("{:02X}", (addr >> (i * 8)) & 0xFF))
            .collect::<Vec<_>>()
            .join(":");
        let product_id = products.get(&mac).cloned().unwrap_or_default();
        let mut dev = BTDevice {
            name: bt.Name()?.to_string(),
            connected: bt.ConnectionStatus()? == BluetoothConnectionStatus::Connected,
            paired: true,
            trusted: true,
            vendor_id: if product_id.is_empty() { "" } else { "004c" }.into(),
            product_id,
            mac,
            ..Default::default()
        };
        if dev.is_supported() {
            dev.hydrate_capabilities();
            devices.push(dev);
        }
    }
    devices.sort_by(|a, b| b.connected.cmp(&a.connected).then_with(|| a.name.cmp(&b.name)));
    Ok(devices)
}

#[cfg(not(windows))]
pub fn list_paired_devices() -> Result<Vec<BTDevice>, String> {
    Err("only available on Windows".into())
}

/// Watches Bluetooth device pairing and connection changes via WinRT `DeviceWatcher`
/// so connect/disconnect updates arrive immediately without waiting for polling.
#[cfg(windows)]
pub fn start_device_watcher<F>(on_change: F) -> Result<(), String>
where
    F: Fn() + Send + Sync + 'static,
{
    use std::sync::Arc;
    use windows::Devices::Bluetooth::BluetoothDevice;
    use windows::Devices::Enumeration::{
        DeviceInformation, DeviceInformationUpdate, DeviceWatcher,
    };
    use windows::Foundation::TypedEventHandler;

    let selector = BluetoothDevice::GetDeviceSelectorFromPairingState(true)
        .map_err(|e| e.to_string())?;
    let watcher = DeviceInformation::CreateWatcherAqsFilter(&selector)
        .map_err(|e| e.to_string())?;

    let cb = Arc::new(on_change);
    let cb_add = cb.clone();
    watcher
        .Added(&TypedEventHandler::new(
            move |_w: &Option<DeviceWatcher>, _info: &Option<DeviceInformation>| {
                cb_add();
                Ok(())
            },
        ))
        .map_err(|e| e.to_string())?;

    let cb_upd = cb.clone();
    watcher
        .Updated(&TypedEventHandler::new(
            move |_w: &Option<DeviceWatcher>, _upd: &Option<DeviceInformationUpdate>| {
                cb_upd();
                Ok(())
            },
        ))
        .map_err(|e| e.to_string())?;

    let cb_rem = cb.clone();
    watcher
        .Removed(&TypedEventHandler::new(
            move |_w: &Option<DeviceWatcher>, _upd: &Option<DeviceInformationUpdate>| {
                cb_rem();
                Ok(())
            },
        ))
        .map_err(|e| e.to_string())?;

    watcher.Start().map_err(|e| e.to_string())?;
    std::mem::forget(watcher);
    Ok(())
}

#[cfg(not(windows))]
pub fn start_device_watcher<F>(_on_change: F) -> Result<(), String>
where
    F: Fn() + Send + Sync + 'static,
{
    Err("only available on Windows".into())
}

/// Connects paired Bluetooth headphones by enabling A2DP Sink + Hands-Free services
/// and forcing an uncached SDP/RFCOMM query to trigger the Windows Bluetooth link.
#[cfg(windows)]
pub fn connect_device(mac: &str) -> Result<(), String> {
    use windows::core::GUID;
    use windows::Devices::Bluetooth::{
        BluetoothCacheMode, BluetoothConnectionStatus, BluetoothDevice,
    };
    use windows::Win32::Devices::Bluetooth::{
        BluetoothFindFirstRadio, BluetoothFindRadioClose, BluetoothSetServiceState,
        BLUETOOTH_ADDRESS, BLUETOOTH_ADDRESS_0, BLUETOOTH_DEVICE_INFO, BLUETOOTH_FIND_RADIO_PARAMS,
        BLUETOOTH_SERVICE_ENABLE,
    };
    use windows::Win32::Foundation::{CloseHandle, HANDLE};

    let addr = parse_mac_u64(mac).ok_or_else(|| "Invalid Bluetooth MAC".to_string())?;

    // 1. Ensure A2DP Audio Sink & Hands-Free services are enabled on the local radio.
    const A2DP_SINK: GUID = GUID::from_u128(0x0000110b_0000_1000_8000_00805f9b34fb);
    const HFP_HF: GUID = GUID::from_u128(0x0000111e_0000_1000_8000_00805f9b34fb);

    unsafe {
        let params = BLUETOOTH_FIND_RADIO_PARAMS {
            dwSize: std::mem::size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32,
        };
        let mut radio = HANDLE::default();
        if let Ok(find) = BluetoothFindFirstRadio(&params, &mut radio) {
            let info = BLUETOOTH_DEVICE_INFO {
                dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
                Address: BLUETOOTH_ADDRESS {
                    Anonymous: BLUETOOTH_ADDRESS_0 { ullLong: addr },
                },
                ..Default::default()
            };
            let _ = BluetoothSetServiceState(radio, &info, &A2DP_SINK, BLUETOOTH_SERVICE_ENABLE);
            let _ = BluetoothSetServiceState(radio, &info, &HFP_HF, BLUETOOTH_SERVICE_ENABLE);
            let _ = CloseHandle(radio);
            let _ = BluetoothFindRadioClose(find);
        }
    }

    // 2. Wake the ACL link through WinRT BluetoothDevice uncached service discovery.
    let bt = BluetoothDevice::FromBluetoothAddressAsync(addr)
        .and_then(|op| op.get())
        .map_err(|e| format!("BluetoothDevice lookup failed: {e}"))?;

    if bt.ConnectionStatus().ok() == Some(BluetoothConnectionStatus::Connected) {
        return Ok(());
    }

    let _ = bt
        .GetRfcommServicesWithCacheModeAsync(BluetoothCacheMode::Uncached)
        .and_then(|op| op.get());

    // Give bthport/audio stack a moment to settle connection status.
    for _ in 0..10 {
        if bt.ConnectionStatus().ok() == Some(BluetoothConnectionStatus::Connected) {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }

    if bt.ConnectionStatus().ok() == Some(BluetoothConnectionStatus::Connected) {
        Ok(())
    } else {
        Err("Headphones did not answer connection request".into())
    }
}

#[cfg(not(windows))]
pub fn connect_device(_mac: &str) -> Result<(), String> {
    Err("only available on Windows".into())
}

/// Cleanly disconnects a Bluetooth Classic device via `IOCTL_BTH_DISCONNECT_DEVICE`.
#[cfg(windows)]
pub fn disconnect_device(mac: &str) -> Result<(), String> {
    use windows::Win32::Devices::Bluetooth::{
        BluetoothFindFirstRadio, BluetoothFindRadioClose, BLUETOOTH_FIND_RADIO_PARAMS,
    };
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::IO::DeviceIoControl;

    /// Official Microsoft WDK `IOCTL_BTH_DISCONNECT_DEVICE` (`CTL_CODE(FILE_DEVICE_BLUETOOTH, 3, METHOD_BUFFERED, FILE_ANY_ACCESS)`).
    const IOCTL_BTH_DISCONNECT_DEVICE: u32 = 0x0041_000C;

    let addr = parse_mac_u64(mac).ok_or_else(|| "Invalid Bluetooth MAC".to_string())?;
    unsafe {
        let params = BLUETOOTH_FIND_RADIO_PARAMS {
            dwSize: std::mem::size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32,
        };
        let mut radio = HANDLE::default();
        let find = BluetoothFindFirstRadio(&params, &mut radio)
            .map_err(|e| format!("No Bluetooth radio found: {e}"))?;
        let mut bytes_ret = 0u32;
        let res = DeviceIoControl(
            radio,
            IOCTL_BTH_DISCONNECT_DEVICE,
            Some((&addr as *const u64).cast()),
            std::mem::size_of::<u64>() as u32,
            None,
            0,
            Some(&mut bytes_ret),
            None,
        );
        let _ = CloseHandle(radio);
        let _ = BluetoothFindRadioClose(find);
        res.map_err(|e| format!("Bluetooth disconnect failed: {e}"))
    }
}

#[cfg(not(windows))]
pub fn disconnect_device(_mac: &str) -> Result<(), String> {
    Err("only available on Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_product_id_and_address() {
        assert_eq!(
            parse_bthenum(
                "{0000110b-0000-1000-8000-00805f9b34fb}_VID&0001004c_PID&2027",
                "7&2b4c&0&aabbccddeeff_C00000000",
            ),
            Some(("AA:BB:CC:DD:EE:FF".into(), "0x2027".into()))
        );
        assert_eq!(
            parse_bthenum(
                "{0000110b-0000-1000-8000-00805f9b34fb}_VID&0001054c_PID&0d58",
                "7&2b4c&0&aabbccddeeff_C00000000",
            ),
            None
        );
        assert_eq!(parse_mac_u64("AA:BB:CC:DD:EE:FF"), Some(0x0000_AABB_CCDD_EEFF));
    }
}
