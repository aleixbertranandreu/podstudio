//! Paired AirPods and Beats, from WinRT and the Bluetooth device registry.
//!
//! WinRT gives name, address and connection, but not the product id, so renamed
//! headphones couldn't be told apart. Windows records it in the key names under
//! `HKLM\SYSTEM\CurrentControlSet\Enum\BTHENUM`.

use podstudio_core::BTDevice;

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
        // A device that can't be opened shouldn't hide the others.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_product_id_and_address() {
        let service = "{0000110b-0000-1000-8000-00805f9b34fb}_VID&0001004C_PID&2027";
        assert_eq!(
            parse_bthenum(service, "7&1f3a2b4c&0&AABBCCDDEE03_C00000000"),
            Some(("AA:BB:CC:DD:EE:03".into(), "0x2027".into()))
        );
        assert_eq!(parse_bthenum(service, "7&1f3a2b4c&0&000000000000"), Some(("00:00:00:00:00:00".into(), "0x2027".into())));
        assert_eq!(parse_bthenum(service, "7&1f3a2b4c&0&short_C0"), None);
        assert_eq!(
            parse_bthenum("{…}_VID&00010075_PID&a013", "7&1&0&AABBCCDDEE03_C0"),
            None,
            "other vendors"
        );
    }
}
