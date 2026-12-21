//! Native zero-polling BlueZ D-Bus (`zbus`) client for:
//! - Instant paired Apple/Beats device discovery (`GetManagedObjects`)
//! - Connect / Disconnect via `org.bluez.Device1`
//! - Real-time `PropertiesChanged` signal listener (0ms connect/disconnect + BLE `0x004C` Continuity proximity)

use futures_util::StreamExt;
use podstudio_core::ble::{parse_apple_continuity, APPLE_COMPANY_ID};
use podstudio_core::{BTDevice, BleProximityEvent};
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use zbus::{Connection, MatchRule, MessageStream, Proxy};

type ManagedObjects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;

fn now_ts() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn parse_modalias(modalias: &str) -> (String, String) {
    // Example: "bluetooth:v004Cp2027d0812"
    let lower = modalias.to_ascii_lowercase();
    let mut vid = String::new();
    let mut pid = String::new();
    if let Some(v_idx) = lower.find('v') {
        let rest = &lower[v_idx + 1..];
        if rest.len() >= 4 {
            vid = rest[..4].to_string();
        }
        if let Some(p_idx) = rest.find('p') {
            let prest = &rest[p_idx + 1..];
            if prest.len() >= 4 {
                pid = format!("0x{}", &prest[..4]);
            }
        }
    }
    (vid, pid)
}

fn extract_str(props: &HashMap<String, OwnedValue>, key: &str) -> String {
    props
        .get(key)
        .and_then(|v| <&str>::try_from(v).ok())
        .map(str::to_string)
        .unwrap_or_default()
}

fn extract_bool(props: &HashMap<String, OwnedValue>, key: &str) -> bool {
    props
        .get(key)
        .and_then(|v| bool::try_from(v).ok())
        .unwrap_or(false)
}

fn extract_i16(props: &HashMap<String, OwnedValue>, key: &str) -> Option<i16> {
    props.get(key).and_then(|v| i16::try_from(v).ok())
}

fn device_from_props(props: &HashMap<String, OwnedValue>) -> Option<BTDevice> {
    let mac = extract_str(props, "Address").to_ascii_uppercase();
    if mac.is_empty() {
        return None;
    }
    let name = {
        let alias = extract_str(props, "Alias");
        if !alias.is_empty() {
            alias
        } else {
            extract_str(props, "Name")
        }
    };
    let modalias = extract_str(props, "Modalias");
    let (vendor_id, product_id) = parse_modalias(&modalias);

    let mut dev = BTDevice {
        mac,
        name,
        connected: extract_bool(props, "Connected"),
        paired: extract_bool(props, "Paired"),
        trusted: extract_bool(props, "Trusted"),
        product_id,
        vendor_id,
        ..Default::default()
    };
    dev.hydrate_capabilities();
    Some(dev)
}

/// Enumerate all paired Bluetooth devices via BlueZ D-Bus `ObjectManager.GetManagedObjects`.
pub async fn list_paired_devices() -> Vec<BTDevice> {
    let Ok(conn) = Connection::system().await else {
        return Vec::new();
    };
    let Ok(proxy) = Proxy::new(
        &conn,
        "org.bluez",
        "/",
        "org.freedesktop.DBus.ObjectManager",
    )
    .await
    else {
        return Vec::new();
    };

    let Ok(objects) = proxy.call::<_, _, ManagedObjects>("GetManagedObjects", &()).await else {
        return Vec::new();
    };

    let mut devices = Vec::new();
    for (_path, ifaces) in objects {
        if let Some(dev_props) = ifaces.get("org.bluez.Device1") {
            if let Some(dev) = device_from_props(dev_props) {
                if dev.paired {
                    devices.push(dev);
                }
            }
        }
    }

    devices.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then_with(|| b.is_apple().cmp(&a.is_apple()))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    devices
}

async fn find_device_path(conn: &Connection, mac: &str) -> Option<OwnedObjectPath> {
    let target = mac.to_ascii_uppercase();
    let proxy = Proxy::new(
        conn,
        "org.bluez",
        "/",
        "org.freedesktop.DBus.ObjectManager",
    )
    .await
    .ok()?;
    let objects: ManagedObjects = proxy.call("GetManagedObjects", &()).await.ok()?;
    for (path, ifaces) in objects {
        if let Some(props) = ifaces.get("org.bluez.Device1") {
            if extract_str(props, "Address").eq_ignore_ascii_case(&target) {
                return Some(path);
            }
        }
    }
    None
}

pub async fn connect_device(mac: &str) -> Result<(), String> {
    let conn = Connection::system()
        .await
        .map_err(|e| format!("System D-Bus unavailable: {e}"))?;
    let path = find_device_path(&conn, mac)
        .await
        .ok_or_else(|| format!("Bluetooth device {mac} not found in BlueZ"))?;
    let proxy = Proxy::new(&conn, "org.bluez", path, "org.bluez.Device1")
        .await
        .map_err(|e| e.to_string())?;
    proxy
        .call::<_, _, ()>("Connect", &())
        .await
        .map_err(|e| format!("Connect failed: {e}"))
}

pub async fn disconnect_device(mac: &str) -> Result<(), String> {
    let conn = Connection::system()
        .await
        .map_err(|e| format!("System D-Bus unavailable: {e}"))?;
    let path = find_device_path(&conn, mac)
        .await
        .ok_or_else(|| format!("Bluetooth device {mac} not found"))?;
    let proxy = Proxy::new(&conn, "org.bluez", path, "org.bluez.Device1")
        .await
        .map_err(|e| e.to_string())?;
    proxy
        .call::<_, _, ()>("Disconnect", &())
        .await
        .map_err(|e| format!("Disconnect failed: {e}"))
}

#[derive(Debug, Clone)]
pub enum BluezSignal {
    DeviceStateChanged,
    BleProximity(BleProximityEvent),
}

fn extract_apple_ble_from_mfr(
    addr: &str,
    rssi: i16,
    mfr_val: &Value<'_>,
) -> Option<BleProximityEvent> {
    let Value::Dict(dict) = mfr_val else {
        return None;
    };
    let apple_key = Value::U16(APPLE_COMPANY_ID);
    let payload_val = dict.get::<Value<'_>, Value<'_>>(&apple_key).ok()??;
    let inner = match &payload_val {
        Value::Value(boxed) => boxed.as_ref(),
        other => other,
    };
    let Value::Array(arr) = inner else {
        return None;
    };
    let mut bytes = Vec::with_capacity(arr.len());
    for elem in arr.iter() {
        if let Ok(b) = u8::try_from(elem) {
            bytes.push(b);
        }
    }
    parse_apple_continuity(addr, rssi, &bytes, now_ts())
}

/// Long-running D-Bus signal watcher that wakes with 0ms latency whenever:
/// 1. Any `org.bluez.Device1` `Connected` / `Alias` / `Paired` property changes.
/// 2. Any Apple `0x004C` BLE Continuity advertisement arrives on `ManufacturerData`.
pub async fn watch_bluez_signals<F>(mut on_signal: F)
where
    F: FnMut(BluezSignal) + Send + 'static,
{
    let Ok(conn) = Connection::system().await else {
        return;
    };

    let Ok(rule) = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender("org.bluez")
        .and_then(|b| b.interface("org.freedesktop.DBus.Properties"))
        .and_then(|b| b.member("PropertiesChanged"))
        .map(|b| b.build())
    else {
        return;
    };

    let Ok(mut stream) = MessageStream::for_match_rule(rule, &conn, Some(64)).await else {
        return;
    };

    while let Some(Ok(msg)) = stream.next().await {
        let body = msg.body();
        let Ok((iface, changed, _invalidated)) =
            body.deserialize::<(String, HashMap<String, OwnedValue>, Vec<String>)>()
        else {
            continue;
        };

        if iface != "org.bluez.Device1" {
            continue;
        }

        if changed.contains_key("Connected")
            || changed.contains_key("Paired")
            || changed.contains_key("Alias")
        {
            on_signal(BluezSignal::DeviceStateChanged);
        }

        if let Some(mfr_owned) = changed.get("ManufacturerData") {
            let path_str = msg
                .header()
                .path()
                .map(|p| p.as_str().to_string())
                .unwrap_or_default();
            // Extract MAC from object path `/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF`
            let addr = path_str
                .rsplit("dev_")
                .next()
                .map(|s| s.replace('_', ":"))
                .unwrap_or_default();
            let rssi = extract_i16(&changed, "RSSI").unwrap_or(-55);
            let mfr_ref: &Value<'_> = mfr_owned;
            if let Some(ev) = extract_apple_ble_from_mfr(&addr, rssi, mfr_ref) {
                on_signal(BluezSignal::BleProximity(ev));
            }
        }
    }
}
