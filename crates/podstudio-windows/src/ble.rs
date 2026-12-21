//! WinRT `BluetoothLEAdvertisementWatcher` for Apple Continuity (`0x004C`) BLE broadcasts.
//! Works on Windows 10/11 with ZERO kernel drivers required.

use podstudio_core::BleProximityEvent;

#[cfg(windows)]
pub fn start_ble_watcher<F>(on_event: F) -> Result<(), String>
where
    F: Fn(BleProximityEvent) + Send + Sync + 'static,
{
    use podstudio_core::ble::{parse_apple_continuity, APPLE_COMPANY_ID};
    use std::sync::Arc;
    use std::time::{SystemTime, UNIX_EPOCH};
    use windows::Devices::Bluetooth::Advertisement::{
        BluetoothLEAdvertisementReceivedEventArgs, BluetoothLEAdvertisementWatcher,
        BluetoothLEScanningMode,
    };
    use windows::Foundation::TypedEventHandler;
    use windows::Storage::Streams::DataReader;

    let watcher = BluetoothLEAdvertisementWatcher::new().map_err(|e| e.to_string())?;
    watcher
        .SetScanningMode(BluetoothLEScanningMode::Passive)
        .map_err(|e| e.to_string())?;

    let cb = Arc::new(on_event);
    let cb_clone = cb.clone();
    let handler = TypedEventHandler::new(
        move |_w: &Option<BluetoothLEAdvertisementWatcher>,
              args: &Option<BluetoothLEAdvertisementReceivedEventArgs>| {
            let Some(ev) = args else {
                return Ok(());
            };
            let addr_u64 = ev.BluetoothAddress().unwrap_or(0);
            let addr = format!(
                "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
                (addr_u64 >> 40) & 0xFF,
                (addr_u64 >> 32) & 0xFF,
                (addr_u64 >> 24) & 0xFF,
                (addr_u64 >> 16) & 0xFF,
                (addr_u64 >> 8) & 0xFF,
                addr_u64 & 0xFF
            );
            let rssi = ev.RawSignalStrengthInDBm().unwrap_or(-80);
            let Ok(adv) = ev.Advertisement() else {
                return Ok(());
            };
            let Ok(mfrs) = adv.ManufacturerData() else {
                return Ok(());
            };
            let now_ts = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs_f64())
                .unwrap_or(0.0);

            for mfr in mfrs {
                if mfr.CompanyId().unwrap_or(0) != APPLE_COMPANY_ID {
                    continue;
                }
                if let Ok(buf) = mfr.Data() {
                    if let Ok(reader) = DataReader::FromBuffer(&buf) {
                        let len = buf.Length().unwrap_or(0) as usize;
                        let mut bytes = vec![0u8; len];
                        if reader.ReadBytes(&mut bytes).is_ok() {
                            if let Some(parsed) =
                                parse_apple_continuity(&addr, rssi, &bytes, now_ts)
                            {
                                cb_clone(parsed);
                            }
                        }
                    }
                }
            }
            Ok(())
        },
    );

    watcher.Received(&handler).map_err(|e| e.to_string())?;
    watcher.Start().map_err(|e| e.to_string())?;
    // Keep watcher alive in a detached thread until process exit
    std::mem::forget(watcher);
    Ok(())
}

#[cfg(not(windows))]
pub fn start_ble_watcher<F>(_on_event: F) -> Result<(), String>
where
    F: Fn(BleProximityEvent) + Send + Sync + 'static,
{
    Err("WinRT BLE watcher is only available on Windows".into())
}
