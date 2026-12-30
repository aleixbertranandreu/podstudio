//! `io.github.aleixbertranandreu.PodStudio` on the session bus: what the panels of GNOME, KDE,
//! Cinnamon and others show, and what they can ask for. See `docs/panels.md`.

use crate::service::LinuxPodStudioService;
use futures_util::StreamExt;
use podstudio_core::panel;
use podstudio_core::DaemonCommand;
use std::collections::HashSet;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;
use tokio::sync::watch;
use zbus::message::Header;
use zbus::{fdo, interface, Connection};

pub const NAME: &str = "io.github.aleixbertranandreu.PodStudio";
pub const PATH: &str = "/io/github/aleixbertranandreu/PodStudio";

struct Bus {
    /// Weak: the bus mustn't keep a service that's shutting down.
    service: Weak<LinuxPodStudioService>,
    panel: watch::Receiver<String>,
    panels: Arc<Mutex<HashSet<String>>>,
}

impl Bus {
    fn service(&self) -> fdo::Result<Arc<LinuxPodStudioService>> {
        self.service.upgrade().ok_or_else(|| fdo::Error::Failed("PodStudio is closing".into()))
    }

    async fn run(&self, cmd: Option<DaemonCommand>) -> fdo::Result<()> {
        let cmd = cmd.ok_or_else(|| fdo::Error::InvalidArgs("There's no such thing".into()))?;
        let reply = self.service()?.execute(cmd).await;
        if reply["ok"] == true {
            return Ok(());
        }
        Err(fdo::Error::Failed(reply["error"].as_str().unwrap_or("That didn't work").into()))
    }
}

#[interface(name = "io.github.aleixbertranandreu.PodStudio1")]
impl Bus {
    /// JSON, as in `podstudio_core::Panel`.
    #[zbus(property)]
    fn state(&self) -> String {
        self.panel.borrow().clone()
    }

    /// A mode (`off`, `transparency`, `adaptive`, `anc`), `cycle`, `connect` or `disconnect`.
    async fn act(&self, name: &str) -> fdo::Result<()> {
        self.run(panel::action(name)).await
    }

    async fn switch(&self, id: &str, on: bool) -> fdo::Result<()> {
        self.run(panel::switch(id, on)).await
    }

    /// How much noise Adaptive lets in, from 0 to 100.
    async fn set_strength(&self, value: u32) -> fdo::Result<()> {
        let value = value.min(100) as u8;
        self.run(Some(DaemonCommand::SetAdaptiveStrength { value })).await
    }

    fn toggle_window(&self) -> fdo::Result<()> {
        self.service()?.toggle_window();
        Ok(())
    }

    /// A panel says it's on screen. PodStudio hides its tray icon until the last one goes.
    fn show_panel(&self, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        if let Some(sender) = header.sender() {
            self.panels.lock().unwrap().insert(sender.to_string());
        }
        self.service()?.set_panel_in_use(true);
        Ok(())
    }

    /// It's no longer on screen. The same happens by itself when its program ends.
    fn hide_panel(&self, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        if let Some(sender) = header.sender() {
            let mut panels = self.panels.lock().unwrap();
            if panels.remove(sender.as_str()) && panels.is_empty() {
                self.service()?.set_panel_in_use(false);
            }
        }
        Ok(())
    }
}

/// Runs until the service is gone. Without a session bus there's nothing to do.
pub async fn serve(service: Weak<LinuxPodStudioService>) {
    let Some(mut panel) = service.upgrade().map(|s| s.watch_panel()) else { return };
    loop {
        if follow(&service, &mut panel).await.is_ok() || service.upgrade().is_none() {
            return;
        }
        tokio::time::sleep(Duration::from_secs(20)).await;
    }
}

async fn follow(
    service: &Weak<LinuxPodStudioService>,
    panel: &mut watch::Receiver<String>,
) -> zbus::Result<()> {
    let panels = Arc::new(Mutex::new(HashSet::new()));
    let conn = Connection::session().await?;
    let bus = Bus {
        service: service.clone(),
        panel: panel.clone(),
        panels: panels.clone(),
    };
    conn.object_server().at(PATH, bus).await?;
    let mut owners = fdo::DBusProxy::new(&conn).await?.receive_name_owner_changed().await?;
    // The name comes last: whoever sees it can already ask.
    conn.request_name(NAME).await?;
    let bus = conn.object_server().interface::<_, Bus>(PATH).await?;
    loop {
        tokio::select! {
            changed = panel.changed() => {
                if changed.is_err() {
                    return Ok(());
                }
                // Only read: a connection being made would keep a writer waiting.
                bus.get().await.state_changed(bus.signal_emitter()).await?;
            }
            gone = owners.next() => {
                let Some(gone) = gone else { return Err(zbus::Error::InvalidReply) };
                let args = gone.args()?;
                if args.new_owner().is_none() {
                    let last = {
                        let mut panels = panels.lock().unwrap();
                        panels.remove(args.name().as_str()) && panels.is_empty()
                    };
                    if let Some(service) = service.upgrade().filter(|_| last) {
                        service.set_panel_in_use(false);
                    }
                }
            }
        }
    }
}
