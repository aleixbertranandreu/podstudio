//! Native zero-polling BlueZ D-Bus (`zbus`) client for:
//! - Instant paired Apple/Beats device discovery (`GetManagedObjects`)
//! - Connect / Disconnect via `org.bluez.Device1`
//! - Real-time `PropertiesChanged` signal listener (0ms connect/disconnect + BLE `0x004C` Continuity proximity)

use futures_util::StreamExt;
use podstudio_core::ble::{
    parse_apple_continuity, APPLE_COMPANY_ID, CONTINUITY_PROXIMITY_PAIRING,
};
use podstudio_core::{BTDevice, BleProximityEvent, Failure};
use crate::attention::Listen;
use podstudio_core::returning::Left;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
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
    /// An adapter was switched on or off, came or went.
    AdapterChanged,
    BleProximity(BleProximityEvent),
    /// A device disconnected, and why.
    Left(String, Left),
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

/// Whether this computer says it's made by Apple. Headphones share themselves only between
/// devices that do.
pub async fn looks_apple() -> bool {
    let Ok(conn) = Connection::system().await else {
        return false;
    };
    adapters(&conn).await.is_some_and(|mut all| {
        all.any(|(_, ifaces)| {
            let modalias = ifaces.get("org.bluez.Adapter1").and_then(|p| p.get("Modalias"));
            modalias
                .and_then(|m| <&str>::try_from(m).ok())
                .is_some_and(|m| m.to_ascii_lowercase().starts_with("bluetooth:v004c"))
        })
    })
}

/// A setting that BlueZ reads and writes for us.
pub struct Characteristic(Proxy<'static>);

impl Characteristic {
    /// The one whose value is at `handle`, if BlueZ has found it.
    pub async fn find(mac: &str, handle: u16) -> Option<Self> {
        let conn = Connection::system().await.ok()?;
        let device = find_device_path(&conn, mac).await?;
        let proxy =
            Proxy::new(&conn, "org.bluez", "/", "org.freedesktop.DBus.ObjectManager").await.ok()?;
        let objects: ManagedObjects = proxy.call("GetManagedObjects", &()).await.ok()?;
        let inside = format!("{}/", device.as_str());
        // BlueZ names them after the entry that announces them, which goes right before.
        let name = format!("/char{:04x}", handle.checked_sub(1)?);
        let (path, _) = objects.into_iter().find(|(path, ifaces)| {
            path.starts_with(&inside)
                && path.ends_with(&name)
                && ifaces.contains_key("org.bluez.GattCharacteristic1")
        })?;
        Proxy::new(&conn, "org.bluez", path, "org.bluez.GattCharacteristic1").await.ok().map(Self)
    }

    pub async fn read(&self) -> Option<Vec<u8>> {
        let options: HashMap<&str, Value<'_>> = HashMap::new();
        self.0.call("ReadValue", &(options,)).await.ok()
    }

    pub async fn write(&self, value: &[u8]) -> Option<()> {
        // Without a type, BlueZ writes in the way each one allows: these don't answer.
        let options: HashMap<&str, Value<'_>> = HashMap::new();
        self.0.call("WriteValue", &(value, options)).await.ok()
    }
}

pub fn can_change_settings() -> bool {
    ["/usr/bin/pkexec", "/bin/pkexec"].iter().any(|p| std::path::Path::new(p).exists())
}

/// Changes who this computer says it is, and restarts Bluetooth. The system asks for the
/// password. Blocks until that's answered.
pub fn set_apple(on: bool) -> Result<(), Failure> {
    let edit = if on { LOOK_APPLE } else { LOOK_NORMAL };
    let script = format!("f={MAIN_CONF}; {edit} && systemctl restart bluetooth.service");
    let done = std::process::Command::new("pkexec")
        .args(["/bin/sh", "-c", &script])
        .stdin(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    done.then_some(()).ok_or(Failure::SharingFailed)
}

/// Sets any other identity aside, to put it back afterwards.
const LOOK_APPLE: &str = r#"touch "$f" && { grep -q '^\[General\]' "$f" || echo '[General]' >> "$f"; } && sed -i -e '/^# Set by PodStudio/,+1d' -e 's/^[[:space:]]*DeviceID[[:space:]]*=/#PodStudio# &/' -e '/^\[General\]/a # Set by PodStudio to share headphones with an iPhone\nDeviceID = bluetooth:004C:0000:0000' "$f""#;
/// Also turns off an Apple identity that someone set by hand.
const LOOK_NORMAL: &str = r#"sed -i -e '/^# Set by PodStudio/,+1d' -e 's/^#PodStudio# //' -e 's/^[[:space:]]*DeviceID[[:space:]]*=[[:space:]]*bluetooth:004[Cc]/#&/' "$f""#;

/// Major device class 4: headphones, speakers and the like.
fn is_audio(class: u32) -> bool {
    (class >> 8) & 0x1F == 4
}

/// The four digits of a product, if that's what it is.
fn known_product(id: &str) -> Option<String> {
    let digits = id.strip_prefix("0x")?;
    (digits.len() == 4 && digits.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| digits.to_ascii_lowercase())
}

/// Whether a device just paired is that model, judged by its whole list of services.
async fn is_verified(device: &Proxy<'_>, product_id: &str) -> bool {
    const SOUND: &str = "0000110b-0000-1000-8000-00805f9b34fb";
    for wait in 0..30 {
        if device.get_property::<bool>("ServicesResolved").await.unwrap_or(false) {
            let modalias = device.get_property::<String>("Modalias").await;
            let uuids = device.get_property::<Vec<String>>("UUIDs").await;
            return matches!((modalias, uuids), (Ok(m), Ok(u)) if is_same_model(&m, &u, product_id));
        }
        // They may hang up right after pairing. Ask only for sound to get the list.
        if wait == 6 {
            let _ = device.call::<_, _, ()>("ConnectProfile", &(SOUND,)).await;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    false
}

/// Apple headphones of that model, that don't also claim to be a keyboard or a mouse.
fn is_same_model(modalias: &str, uuids: &[String], product_id: &str) -> bool {
    let Some(product) = known_product(product_id) else { return false };
    let input = |uuid: &String| uuid.starts_with("00001124") || uuid.starts_with("00001812");
    modalias.to_ascii_lowercase().starts_with(&format!("bluetooth:v004cp{product}d"))
        && !uuids.iter().any(input)
}

/// Pairs again with headphones the user has put in pairing mode: they remember who this
/// computer said it was the first time. They stay paired until they show up ready.
pub async fn pair_again(mac: &str, product_id: &str) -> Result<(), Failure> {
    let failed = |_| Failure::PairingFailed;
    // Without a model to compare with, keep the pairing there is.
    known_product(product_id).ok_or(Failure::Unsupported)?;
    let conn = Connection::system().await.map_err(|_| Failure::BluetoothOff)?;
    let (adapter, _) =
        adapters(&conn).await.and_then(|mut all| all.next()).ok_or(Failure::BluetoothOff)?;
    let adapter = Proxy::new(&conn, "org.bluez", adapter, "org.bluez.Adapter1").await.map_err(failed)?;
    let _ = disconnect_device(mac).await;
    let classic: HashMap<&str, Value<'_>> = HashMap::from([("Transport", Value::from("bredr"))]);
    adapter.call::<_, _, ()>("SetDiscoveryFilter", &(classic,)).await.map_err(failed)?;
    adapter.call::<_, _, ()>("StartDiscovery", &()).await.map_err(failed)?;
    let mut result = Err(Failure::PairingFailed);
    let mut forgotten = false;
    for _ in 0..90 {
        tokio::time::sleep(Duration::from_secs(1)).await;
        // Only devices in pairing mode answer a search, and only those get a signal strength.
        let Some(path) = find_device_path(&conn, mac).await else { continue };
        let Ok(device) = Proxy::new(&conn, "org.bluez", path.clone(), "org.bluez.Device1").await
        else {
            continue;
        };
        let class = device.get_property::<u32>("Class").await.unwrap_or(0);
        if device.get_property::<i16>("RSSI").await.is_err() || !is_audio(class) {
            continue;
        }
        if !forgotten {
            adapter.call::<_, _, ()>("RemoveDevice", &(path,)).await.map_err(failed)?;
            forgotten = true;
            continue;
        }
        if device.call::<_, _, ()>("Pair", &()).await.is_ok() {
            // Anything can answer with that address: make sure it's the same headphones, before
            // trusting them and once everything is connected.
            if is_verified(&device, product_id).await {
                result = device
                    .call::<_, _, ()>("Connect", &())
                    .await
                    .map_err(|_| Failure::ConnectFailed);
                if is_verified(&device, product_id).await {
                    let _ = device.set_property("Trusted", true).await;
                    break;
                }
            }
            let _ = adapter.call::<_, _, ()>("RemoveDevice", &(path,)).await;
            result = Err(Failure::PairingFailed);
            break;
        }
    }
    let _ = adapter.call::<_, _, ()>("StopDiscovery", &()).await;
    result
}

const ENABLE_LE: &str =
    "sed -i -E 's/^[[:space:]]*ControllerMode[[:space:]]*=[[:space:]]*bredr[[:space:]]*$/ControllerMode = dual/'";

fn is_classic_only(conf: &str) -> bool {
    conf.lines().any(|l| {
        l.split_once('=')
            .is_some_and(|(k, v)| k.trim() == "ControllerMode" && v.trim() == "bredr")
    })
}

/// Listens for the headphones' broadcasts, which is how a case says it was opened.
/// BlueZ stops by itself if the connection that asked goes away.
pub struct Scanner {
    /// The adapter listening by itself.
    monitor: Option<Connection>,
    /// Asking around.
    scan: Option<Connection>,
    /// This adapter can't listen by itself: don't try on every turn.
    scan_only: bool,
    on_found: OnFound,
}

type OnFound = Arc<dyn Fn(BleProximityEvent) + Send + Sync>;

impl Scanner {
    /// `on_found` gets what headphones say when they're first heard. What changes later
    /// arrives through `watch_bluez_signals`.
    pub fn new(on_found: impl Fn(BleProximityEvent) + Send + Sync + 'static) -> Self {
        Self {
            monitor: None,
            scan: None,
            scan_only: false,
            on_found: Arc::new(on_found),
        }
    }

    /// Whether the adapter is listening by itself.
    pub fn listens_alone(&self) -> bool {
        self.monitor.as_ref().is_some_and(|c| !c.is_closed())
    }

    pub async fn set(&mut self, listen: Listen) {
        if listen == Listen::Off {
            if let Some(conn) = self.monitor.take() {
                // Closing the connection takes the monitor away.
                let _ = conn.close().await;
            }
        } else if !self.scan_only && !self.listens_alone() {
            self.monitor = monitor::register(self.on_found.clone()).await.ok();
            self.scan_only = self.monitor.is_none();
        }
        if listen == Listen::Closely {
            self.start_scan().await;
        } else {
            self.stop_scan().await;
        }
    }

    /// Bluetooth restarted or changed: BlueZ forgot what we asked for, without a word.
    pub async fn reset(&mut self) {
        self.set(Listen::Off).await;
        self.scan_only = false;
    }

    async fn start_scan(&mut self) {
        if self.scan.is_some() {
            return;
        }
        // Some adapters refuse a scan limited to LE: then ask for a general one.
        for transport in ["le", "auto"] {
            if let Ok(conn) = Self::begin(transport).await {
                self.scan = Some(conn);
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

    async fn stop_scan(&mut self) {
        let Some(conn) = self.scan.take() else { return };
        if let Some(path) = adapter_path(&conn).await {
            if let Ok(adapter) = Proxy::new(&conn, "org.bluez", path, "org.bluez.Adapter1").await {
                let _ = adapter.call::<_, _, ()>("StopDiscovery", &()).await;
            }
        }
        let _ = conn.close().await;
    }
}

/// BlueZ's advertisement monitor: it listens by itself, without asking around, and only
/// wakes this program for the headphones' kind of broadcast. Only used if the adapter itself
/// does the filtering, which is what saves power. Some versions of BlueZ also need
/// `Experimental = true`.
mod monitor {
    use super::*;
    use zbus::interface;

    const ROOT: &str = "/com/podstudio/monitor";
    const MANAGER: &str = "org.bluez.AdvertisementMonitorManager1";
    const IN_THE_ADAPTER: &str = "controller-patterns";
    /// Manufacturer data, in advertising data types.
    const MANUFACTURER: u8 = 0xFF;
    /// BlueZ accepts the request first and says later whether it could activate it.
    const ACTIVATION: Duration = Duration::from_secs(2);

    enum Status {
        Active,
        Refused,
    }

    struct Monitor {
        on_found: OnFound,
        status: tokio::sync::mpsc::UnboundedSender<Status>,
    }

    #[interface(name = "org.bluez.AdvertisementMonitor1")]
    impl Monitor {
        async fn release(&self, #[zbus(connection)] conn: &Connection) {
            let _ = self.status.send(Status::Refused);
            // Also later on, as when Bluetooth restarts: closed, `Scanner` starts again.
            let _ = conn.clone().close().await;
        }

        fn activate(&self) {
            let _ = self.status.send(Status::Active);
        }

        async fn device_found(&self, device: OwnedObjectPath, #[zbus(connection)] conn: &Connection) {
            let (on_found, conn) = (self.on_found.clone(), conn.clone());
            // Not here: BlueZ is waiting for this call to end.
            tokio::spawn(async move {
                if let Some(ev) = read_broadcast(&conn, &device).await {
                    on_found(ev);
                }
            });
        }

        fn device_lost(&self, _device: OwnedObjectPath) {}

        #[zbus(property, name = "Type")]
        fn kind(&self) -> &str {
            "or_patterns"
        }

        /// Repeats at most every half a second. Left out, only the first broadcast would
        /// arrive, and never what changes after it.
        #[zbus(property, name = "RSSISamplingPeriod")]
        fn sampling_period(&self) -> u16 {
            5
        }

        /// Where to look, in what kind of data, and what for.
        #[zbus(property)]
        fn patterns(&self) -> Vec<(u8, u8, Vec<u8>)> {
            let [lo, hi] = APPLE_COMPANY_ID.to_le_bytes();
            vec![(0, MANUFACTURER, vec![lo, hi, CONTINUITY_PROXIMITY_PAIRING])]
        }
    }

    async fn read_broadcast(conn: &Connection, device: &OwnedObjectPath) -> Option<BleProximityEvent> {
        let proxy = Proxy::new(conn, "org.bluez", device, "org.freedesktop.DBus.Properties")
            .await
            .ok()?;
        let props: HashMap<String, OwnedValue> =
            proxy.call("GetAll", &("org.bluez.Device1",)).await.ok()?;
        let rssi = extract_i16(&props, "RSSI").unwrap_or(-100);
        extract_apple_ble_from_mfr(&address_of(device.as_str()), rssi, props.get("ManufacturerData")?)
    }

    pub async fn register(on_found: OnFound) -> zbus::Result<Connection> {
        let (status, mut answer) = tokio::sync::mpsc::unbounded_channel();
        let conn = Connection::system().await?;
        let adapter = adapter_path(&conn)
            .await
            .ok_or_else(|| zbus::Error::Failure("no adapter".into()))?;
        let manager = Proxy::new(&conn, "org.bluez", adapter, MANAGER).await?;
        let features: Vec<String> = manager.get_property("SupportedFeatures").await?;
        if !features.iter().any(|f| f == IN_THE_ADAPTER) {
            return Err(zbus::Error::Failure("the adapter doesn't filter".into()));
        }
        let server = conn.object_server();
        server.at(ROOT, zbus::fdo::ObjectManager).await?;
        server.at(format!("{ROOT}/0"), Monitor { on_found, status }).await?;
        let root = zbus::zvariant::ObjectPath::try_from(ROOT)?;
        manager.call::<_, _, ()>("RegisterMonitor", &(root,)).await?;
        match tokio::time::timeout(ACTIVATION, answer.recv()).await {
            Ok(Some(Status::Active)) => Ok(conn),
            _ => {
                let _ = conn.close().await;
                Err(zbus::Error::Failure("monitor not activated".into()))
            }
        }
    }
}

/// `/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF`
fn address_of(path: &str) -> String {
    path.rsplit("dev_").next().unwrap_or_default().replace('_', ":")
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

/// Tells when the computer is about to sleep (`true`) and when it wakes up.
pub async fn watch_sleep(mut on_change: impl FnMut(bool)) -> zbus::Result<()> {
    let conn = Connection::system().await?;
    let rule = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender("org.freedesktop.login1")?
        .interface("org.freedesktop.login1.Manager")?
        .member("PrepareForSleep")?
        .build();
    let mut stream = MessageStream::for_match_rule(rule, &conn, None).await?;
    while let Some(msg) = stream.next().await {
        if let Ok(asleep) = msg?.body().deserialize::<bool>() {
            on_change(asleep);
        }
    }
    Ok(())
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
                    on_signal(BluezSignal::AdapterChanged);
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
                if restarted {
                    on_signal(BluezSignal::AdapterChanged);
                } else if props.as_ref().is_some_and(|p| extract_bool(p, "Paired")) {
                    on_signal(BluezSignal::DeviceStateChanged);
                }
                let Some(props) = props else {
                    continue;
                };
                (path.to_string(), props)
            }
            "Disconnected" => {
                if let Ok((reason, _)) = body.deserialize::<(String, String)>() {
                    let path = header.path().map(|p| p.to_string()).unwrap_or_default();
                    on_signal(BluezSignal::Left(address_of(&path), Left::from_reason(&reason)));
                }
                continue;
            }
            "InterfacesRemoved" => {
                if let Ok((path, ifaces)) = body.deserialize::<(OwnedObjectPath, Vec<String>)>() {
                    strength.remove(path.as_str());
                    if ifaces.iter().any(|i| i == "org.bluez.Adapter1") {
                        on_signal(BluezSignal::AdapterChanged);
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
        let addr = address_of(&path);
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
    fn pairs_only_with_the_same_headphones() {
        let sink = vec!["0000110b-0000-1000-8000-00805f9b34fb".to_string()];
        let keyboard = vec!["00001124-0000-1000-8000-00805f9b34fb".to_string()];
        assert!(is_same_model("bluetooth:v004Cp2027d0F3A", &sink, "0x2027"));
        assert!(!is_same_model("bluetooth:v004Cp2014d0F3A", &sink, "0x2027"));
        assert!(!is_same_model("bluetooth:v004Cp2027d0F3A", &keyboard, "0x2027"));
        assert!(!is_same_model("", &sink, "0x2027"));
        for unknown in ["", "0x", "0x20", "2027", "0x20277", "0xzzzz"] {
            assert!(!is_same_model("bluetooth:v004Cp2027d0F3A", &sink, unknown), "{unknown}");
        }
        assert!(is_audio(0x240418) && !is_audio(0x002540));
    }

    #[test]
    fn looking_like_apple_can_be_undone() {
        let run = |edit: &str, conf: &str| {
            static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let file = std::env::temp_dir().join(format!("podstudio-id-{}-{n}.conf", std::process::id()));
            std::fs::write(&file, conf).unwrap();
            let script = format!("f={}; {edit}", file.display());
            assert!(std::process::Command::new("/bin/sh").args(["-c", &script]).status().unwrap().success());
            let after = std::fs::read_to_string(&file).unwrap();
            let _ = std::fs::remove_file(&file);
            after
        };
        let ids = |conf: &str| {
            let ids = conf.lines().filter(|l| l.trim_start().starts_with("DeviceID"));
            ids.map(str::to_string).collect::<Vec<_>>()
        };
        for conf in [
            "[General]\n#DeviceID = bluetooth:1234:5678:abcd\n\n[Policy]\nAutoEnable=true\n",
            "[General]\n DeviceID=usb:1:2:3\nName = x\n",
        ] {
            let on = run(LOOK_APPLE, conf);
            assert_eq!(ids(&on), ["DeviceID = bluetooth:004C:0000:0000"]);
            assert_eq!(run(LOOK_APPLE, &on), on, "twice is the same");
            assert_eq!(run(LOOK_NORMAL, &on), conf);
        }
        let on = run(LOOK_APPLE, "");
        assert_eq!(ids(&on).len(), 1);
        assert_eq!(run(LOOK_NORMAL, &on), "[General]\n");
        let by_hand = run(LOOK_NORMAL, "[General]\nDeviceID = bluetooth:004C:0000:0000\n");
        assert!(ids(&by_hand).is_empty());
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
