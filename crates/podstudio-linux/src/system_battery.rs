//! Tells BlueZ the headphones' battery (`org.bluez.BatteryProviderManager1`), so UPower and
//! with it GNOME, KDE and any other desktop show it next to the laptop's own, with no extension.

use crate::bluez::find_device_path;
use std::time::Duration;
use tokio::sync::watch;
use zbus::zvariant::{ObjectPath, OwnedObjectPath};
use zbus::{fdo, interface, Connection, Proxy};

const ROOT: &str = "/io/github/aleixbertranandreu/podstudio";

/// Address and level of the headphones in use, or nothing when they aren't connected.
pub type Level = Option<(String, u8)>;

struct Battery {
    device: OwnedObjectPath,
    level: u8,
}

#[interface(name = "org.bluez.BatteryProvider1")]
impl Battery {
    #[zbus(property)]
    fn device(&self) -> ObjectPath<'_> {
        self.device.as_ref()
    }

    #[zbus(property)]
    fn percentage(&self) -> u8 {
        self.level
    }

    #[zbus(property)]
    fn source(&self) -> &str {
        "PodStudio"
    }
}

/// A battery BlueZ knows about. It forgets it when this is dropped, because the
/// connection to the bus ends.
struct Shared {
    mac: String,
    path: String,
    conn: Connection,
}

impl Shared {
    async fn new(mac: &str, level: u8) -> zbus::Result<Self> {
        let conn = Connection::system().await?;
        let device = find_device_path(&conn, mac)
            .await
            .ok_or(zbus::Error::InterfaceNotFound)?;
        let hci = device
            .rsplit_once('/')
            .map_or("/", |(hci, _)| hci)
            .to_string();
        let path = format!("{ROOT}/dev_{}", mac.replace(':', "_"));
        let server = conn.object_server();
        server.at(ROOT, fdo::ObjectManager).await?;
        server.at(path.as_str(), Battery { device, level }).await?;
        Proxy::new(&conn, "org.bluez", hci, "org.bluez.BatteryProviderManager1")
            .await?
            .call::<_, _, ()>("RegisterBatteryProvider", &ObjectPath::try_from(ROOT)?)
            .await?;
        Ok(Self {
            mac: mac.to_string(),
            path,
            conn,
        })
    }

    async fn set(&self, level: u8) -> zbus::Result<()> {
        let battery = self
            .conn
            .object_server()
            .interface::<_, Battery>(self.path.as_str())
            .await?;
        battery.get_mut().await.level = level;
        let now = battery.get().await;
        now.percentage_changed(battery.signal_emitter()).await
    }
}

/// Follows `levels` until its sender is gone.
pub async fn share(mut levels: watch::Receiver<Level>) {
    let mut shared: Option<Shared> = None;
    loop {
        let wanted = levels.borrow_and_update().clone();
        let done = match (&wanted, &shared) {
            (None, _) => {
                shared = None;
                true
            }
            (Some((mac, level)), Some(s)) if *mac == s.mac => s.set(*level).await.is_ok(),
            (Some((mac, level)), _) => {
                drop(shared.take());
                shared = Shared::new(mac, *level).await.ok();
                shared.is_some()
            }
        };
        if done {
            if levels.changed().await.is_err() {
                return;
            }
        } else {
            // BlueZ may be restarting: start again in a while.
            shared = None;
            if let Ok(Err(_)) =
                tokio::time::timeout(Duration::from_secs(20), levels.changed()).await
            {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Against the real BlueZ, with paired headphones that don't need to be connected:
    /// `PS_MAC=… cargo test -p podstudio-linux battery_reaches_bluez -- --ignored`
    #[tokio::test]
    #[ignore]
    async fn battery_reaches_bluez() {
        let mac = std::env::var("PS_MAC").expect("PS_MAC");
        let bus = Connection::system().await.unwrap();
        let device = find_device_path(&bus, &mac).await.unwrap();
        let read = || async {
            tokio::time::sleep(Duration::from_millis(400)).await;
            let p = Proxy::new(&bus, "org.bluez", &device, "org.bluez.Battery1")
                .await
                .unwrap();
            p.get_property::<u8>("Percentage").await.ok()
        };
        let (tx, rx) = watch::channel(Some((mac.clone(), 73)));
        let task = tokio::spawn(share(rx));
        assert_eq!(read().await, Some(73));
        tx.send(Some((mac.clone(), 72))).unwrap();
        assert_eq!(read().await, Some(72));
        tx.send(None).unwrap();
        assert_eq!(read().await, None, "still there after disconnecting");
        tx.send(Some((mac, 51))).unwrap();
        assert_eq!(read().await, Some(51));
        drop(tx);
        task.await.unwrap();
        assert_eq!(read().await, None, "still there after quitting");
    }
}
