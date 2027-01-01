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

/// Paired AirPods and Beats. Finding them takes a while, so they're kept: whether they're
/// connected can then be asked often.
#[derive(Default)]
pub struct Paired {
    #[cfg(windows)]
    known: Vec<(BTDevice, windows::Devices::Bluetooth::BluetoothDevice)>,
}

impl Paired {
    /// Connected ones first. `again` looks for new ones too. None if Bluetooth doesn't answer.
    #[cfg(windows)]
    pub fn list(&mut self, again: bool) -> Option<Vec<BTDevice>> {
        use windows::Devices::Bluetooth::BluetoothConnectionStatus;

        if again {
            self.known = find_paired().ok()?;
        }
        for (dev, bt) in &mut self.known {
            dev.connected = bt.ConnectionStatus().ok() == Some(BluetoothConnectionStatus::Connected);
            if let Ok(name) = bt.Name() {
                dev.name = name.to_string();
            }
        }
        let mut list: Vec<_> = self.known.iter().map(|(dev, _)| dev.clone()).collect();
        list.sort_by(|a, b| b.connected.cmp(&a.connected).then_with(|| a.name.cmp(&b.name)));
        Some(list)
    }

    #[cfg(not(windows))]
    pub fn list(&mut self, _again: bool) -> Option<Vec<BTDevice>> {
        None
    }
}

#[cfg(windows)]
fn find_paired(
) -> windows::core::Result<Vec<(BTDevice, windows::Devices::Bluetooth::BluetoothDevice)>> {
    use windows::Devices::Bluetooth::BluetoothDevice;
    use windows::Devices::Enumeration::DeviceInformation;

    let products = registry::product_ids();
    let selector = BluetoothDevice::GetDeviceSelectorFromPairingState(true)?;
    let mut devices = Vec::new();
    for info in DeviceInformation::FindAllAsyncAqsFilter(&selector)?.get()? {
        let found = info
            .Id()
            .and_then(|id| BluetoothDevice::FromIdAsync(&id))
            .and_then(|op| op.get())
            .and_then(|bt| Ok((bt.BluetoothAddress()?, bt.Name()?.to_string(), bt)));
        let Ok((addr, name, bt)) = found else { continue };
        let mac = (0..6)
            .rev()
            .map(|i| format!("{:02X}", (addr >> (i * 8)) & 0xFF))
            .collect::<Vec<_>>()
            .join(":");
        let product_id = products.get(&mac).cloned().unwrap_or_default();
        let mut dev = BTDevice {
            name,
            paired: true,
            trusted: true,
            vendor_id: if product_id.is_empty() { "" } else { "004c" }.into(),
            product_id,
            mac,
            ..Default::default()
        };
        if dev.is_supported() {
            dev.hydrate_capabilities();
            devices.push((dev, bt));
        }
    }
    Ok(devices)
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

/// Connects them the way Windows' own sound settings do: by asking their audio device to.
#[cfg(windows)]
pub fn connect_device(mac: &str, name: &str) -> Result<(), String> {
    use std::time::Duration;
    use windows::Devices::Bluetooth::{
        BluetoothCacheMode, BluetoothConnectionStatus, BluetoothDevice,
    };

    let addr = parse_mac_u64(mac).ok_or("That isn't a Bluetooth address")?;
    let bt = BluetoothDevice::FromBluetoothAddressAsync(addr)
        .and_then(|op| op.get())
        .map_err(|e| e.to_string())?;
    let connected = || bt.ConnectionStatus().ok() == Some(BluetoothConnectionStatus::Connected);
    if !crate::audio::ask_to_connect(mac, name) {
        // No audio device to ask. Looking at what they offer connects to them for a while, and
        // they usually take it from there.
        let _ = bt
            .GetRfcommServicesWithCacheModeAsync(BluetoothCacheMode::Uncached)
            .and_then(|op| op.get());
    }
    for _ in 0..40 {
        if connected() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Err("The headphones didn't answer".into())
}

#[cfg(not(windows))]
pub fn connect_device(_mac: &str, _name: &str) -> Result<(), String> {
    Err("only available on Windows".into())
}

/// Ends their connection to this computer.
#[cfg(windows)]
pub fn disconnect_device(mac: &str, name: &str) -> Result<(), String> {
    hang_up(mac).or_else(|err| crate::audio::ask_to_disconnect(mac, name).then_some(()).ok_or(err))
}

#[cfg(windows)]
fn hang_up(mac: &str) -> Result<(), String> {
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
pub fn disconnect_device(_mac: &str, _name: &str) -> Result<(), String> {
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
