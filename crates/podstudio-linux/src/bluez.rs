//! Native zero-polling BlueZ D-Bus (`zbus`) client for:
//! - Instant paired Apple/Beats device discovery (`GetManagedObjects`)
//! - Connect / Disconnect via `org.bluez.Device1`
//! - Real-time `PropertiesChanged` signal listener (0ms connect/disconnect + BLE `0x004C` Continuity proximity)

use futures_util::StreamExt;
use podstudio_core::ble::{parse_apple_continuity, APPLE_COMPANY_ID};
use podstudio_core::{BTDevice, BleProximityEvent, Failure};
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

/// Paired AirPods and Beats, connected ones first, via BlueZ D-Bus `ObjectManager.GetManagedObjects`.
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
                if dev.paired && dev.is_supported() {
                    devices.push(dev);
                }
            }
        }
    }

    devices.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    devices
}

pub(crate) async fn find_device_path(conn: &Connection, mac: &str) -> Option<OwnedObjectPath> {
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

async fn call_device<B>(mac: &str, method: &str, body: &B) -> Result<(), Failure>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    let conn = Connection::system()
        .await
        .map_err(|_| Failure::BluetoothOff)?;
    let path = find_device_path(&conn, mac)
        .await
        .ok_or(Failure::NoDevice)?;
    let proxy = Proxy::new(&conn, "org.bluez", path, "org.bluez.Device1")
        .await
        .map_err(|_| Failure::BluetoothOff)?;
    proxy.call::<_, _, ()>(method, body).await.map_err(|e| {
        if e.to_string().contains("org.bluez.Error.NotReady") {
            Failure::BluetoothOff
        } else {
            Failure::ConnectFailed
        }
    })
}

pub async fn connect_device(mac: &str) -> Result<(), Failure> {
    call_device(mac, "Connect", &()).await
}

/// Asks for the stereo (A2DP) channel alone, on a device that's already connected.
pub async fn connect_stereo(mac: &str) -> Result<(), Failure> {
    call_device(mac, "ConnectProfile", &"0000110b-0000-1000-8000-00805f9b34fb").await
}

pub async fn disconnect_device(mac: &str) -> Result<(), Failure> {
    call_device(mac, "Disconnect", &()).await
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

const MAIN_CONF: &str = "/etc/bluetooth/main.conf";

/// Whether broadcasts can be heard. BlueZ may be set to classic Bluetooth only, a common
/// tweak for pairing AirPods.
pub async fn has_low_energy() -> bool {
    // An adapter with LE running offers this interface; without it, ask the settings.
    adapter_with("org.bluez.LEAdvertisingManager1").await || !is_set_to_classic()
}

fn is_set_to_classic() -> bool {
    is_classic_only(&std::fs::read_to_string(MAIN_CONF).unwrap_or_default())
}

/// Whether `enable_low_energy` can work here.
pub fn can_enable_low_energy() -> bool {
    is_set_to_classic()
        && ["/usr/bin/pkexec", "/bin/pkexec"].iter().any(|p| std::path::Path::new(p).exists())
}

/// Takes back that tweak and restarts Bluetooth. The system asks for the password.
/// Blocks until that's answered.
pub fn enable_low_energy() -> Result<(), Failure> {
    let script = format!("{ENABLE_LE} {MAIN_CONF} && systemctl restart bluetooth.service");
    let done = std::process::Command::new("pkexec")
        .args(["/bin/sh", "-c", &script])
        .stdin(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    done.then_some(()).ok_or(Failure::LowEnergyFailed)
}

const ENABLE_LE: &str =
    "sed -i -E 's/^[[:space:]]*ControllerMode[[:space:]]*=[[:space:]]*bredr[[:space:]]*$/ControllerMode = dual/'";

fn is_classic_only(conf: &str) -> bool {
    conf.lines().any(|l| {
        l.split_once('=')
            .is_some_and(|(k, v)| k.trim() == "ControllerMode" && v.trim() == "bredr")
    })
}

/// Looks for nearby Bluetooth LE broadcasts, which is how a case says it was opened.
/// BlueZ stops by itself if the connection that asked goes away.
#[derive(Default)]
pub struct Scanner {
    conn: Option<Connection>,
}

impl Scanner {
    pub fn is_on(&self) -> bool {
        self.conn.is_some()
    }

    pub async fn start(&mut self) {
        if self.is_on() {
            return;
        }
        // Some adapters refuse a scan limited to LE: then ask for a general one.
        for transport in ["le", "auto"] {
            if let Ok(conn) = Self::begin(transport).await {
                self.conn = Some(conn);
                return;
            }
        }
    }

    async fn begin(transport: &str) -> zbus::Result<Connection> {
        let conn = Connection::system().await?;
        let path = adapter_path(&conn)
            .await
            .ok_or_else(|| zbus::Error::Failure("no adapter".into()))?;
        let adapter = Proxy::new(&conn, "org.bluez", path, "org.bluez.Adapter1").await?;
        let filter = HashMap::from([
            ("Transport", Value::from(transport)),
            ("DuplicateData", Value::from(true)),
        ]);
        adapter.call::<_, _, ()>("SetDiscoveryFilter", &(filter,)).await?;
        adapter.call::<_, _, ()>("StartDiscovery", &()).await?;
        Ok(conn)
    }

    pub async fn stop(&mut self) {
        let Some(conn) = self.conn.take() else { return };
        if let Some(path) = adapter_path(&conn).await {
            if let Ok(adapter) = Proxy::new(&conn, "org.bluez", path, "org.bluez.Adapter1").await {
                let _ = adapter.call::<_, _, ()>("StopDiscovery", &()).await;
            }
        }
        let _ = conn.close().await;
    }
}

/// Whether an adapter that's switched on offers an interface.
async fn adapter_with(interface: &str) -> bool {
    let Ok(conn) = Connection::system().await else {
        return false;
    };
    adapters(&conn).await.is_some_and(|mut all| all.any(|(_, ifaces)| ifaces.contains_key(interface)))
}

/// The first adapter that's switched on.
async fn adapter_path(conn: &Connection) -> Option<OwnedObjectPath> {
    adapters(conn).await?.next().map(|(path, _)| path)
}

/// Adapters that are switched on, with everything they offer.
async fn adapters(
    conn: &Connection,
) -> Option<impl Iterator<Item = (OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>)>> {
    let proxy = Proxy::new(conn, "org.bluez", "/", "org.freedesktop.DBus.ObjectManager")
        .await
        .ok()?;
    let objects: ManagedObjects = proxy.call("GetManagedObjects", &()).await.ok()?;
    Some(objects.into_iter().filter(|(_, ifaces)| {
        ifaces.get("org.bluez.Adapter1").is_some_and(|a| extract_bool(a, "Powered"))
    }))
}

/// Follows BlueZ's signals: devices that connect, pair or change name, and Apple
/// broadcasts (`0x004C`), both from devices already known and from new ones.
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
        .map(|b| b.build())
    else {
        return;
    };
    let Ok(mut stream) = MessageStream::for_match_rule(rule, &conn, Some(64)).await else {
        return;
    };
    // BlueZ only repeats the signal strength when it changes.
    let mut strength: HashMap<String, i16> = HashMap::new();

    while let Some(Ok(msg)) = stream.next().await {
        let header = msg.header();
        let member = header.member().map(|m| m.to_string()).unwrap_or_default();
        let body = msg.body();
        let (path, props) = match member.as_str() {
            "PropertiesChanged" => {
                let Ok((iface, changed, _)) =
                    body.deserialize::<(String, HashMap<String, OwnedValue>, Vec<String>)>()
                else {
                    continue;
                };
                if iface == "org.bluez.Adapter1" && changed.contains_key("Powered") {
                    on_signal(BluezSignal::DeviceStateChanged);
                }
                if iface != "org.bluez.Device1" {
                    continue;
                }
                let path = header.path().map(|p| p.to_string()).unwrap_or_default();
                if ["Connected", "Paired", "Alias"].iter().any(|k| changed.contains_key(*k)) {
                    on_signal(BluezSignal::DeviceStateChanged);
                }
                (path, changed)
            }
            "InterfacesAdded" => {
                type Added = (OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>);
                let Ok((path, mut ifaces)) = body.deserialize::<Added>() else {
                    continue;
                };
                // An adapter that comes back, as when Bluetooth restarts, brings LE and
                // the paired devices with it.
                let restarted = ["org.bluez.Adapter1", "org.bluez.LEAdvertisingManager1"]
                    .iter()
                    .any(|i| ifaces.contains_key(*i));
                let props = ifaces.remove("org.bluez.Device1");
                if restarted || props.as_ref().is_some_and(|p| extract_bool(p, "Paired")) {
                    on_signal(BluezSignal::DeviceStateChanged);
                }
                let Some(props) = props else {
                    continue;
                };
                (path.to_string(), props)
            }
            "InterfacesRemoved" => {
                if let Ok((path, ifaces)) = body.deserialize::<(OwnedObjectPath, Vec<String>)>() {
                    strength.remove(path.as_str());
                    if ifaces.iter().any(|i| i == "org.bluez.Adapter1") {
                        on_signal(BluezSignal::DeviceStateChanged);
                    }
                }
                continue;
            }
            _ => continue,
        };

        if let Some(rssi) = extract_i16(&props, "RSSI") {
            strength.insert(path.clone(), rssi);
        }
        let Some(data) = props.get("ManufacturerData") else {
            continue;
        };
        // `/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF`
        let addr = path.rsplit("dev_").next().unwrap_or_default().replace('_', ":");
        let rssi = strength.get(&path).copied().unwrap_or(-100);
        if let Some(ev) = extract_apple_ble_from_mfr(&addr, rssi, data) {
            on_signal(BluezSignal::BleProximity(ev));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_classic_only_bluetooth() {
        assert!(is_classic_only("[General]\nControllerMode = bredr\n"));
        assert!(!is_classic_only("[General]\n#ControllerMode = bredr\n"));
        assert!(!is_classic_only("ControllerMode = dual\n"));
    }

    #[test]
    fn turning_le_on_changes_only_that_line() {
        let file = std::env::temp_dir().join(format!("podstudio-main-{}.conf", std::process::id()));
        let conf = "[General]\n#ControllerMode = bredr\n ControllerMode=bredr \nFastConnectable = true\n";
        std::fs::write(&file, conf).unwrap();
        let script = format!("{ENABLE_LE} {}", file.display());
        assert!(std::process::Command::new("/bin/sh").args(["-c", &script]).status().unwrap().success());
        let after = std::fs::read_to_string(&file).unwrap();
        let _ = std::fs::remove_file(&file);
        assert_eq!(after, conf.replace(" ControllerMode=bredr ", "ControllerMode = dual"));
        assert!(!is_classic_only(&after));
    }
}
