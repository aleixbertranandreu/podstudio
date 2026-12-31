//! The tray icon. It speaks StatusNotifierItem itself, so nothing graphical is loaded for it.

use ksni::menu::{MenuItem, StandardItem};
use ksni::{Handle, Icon, Status, ToolTip, TrayMethods};
use podstudio_core::{
    DaemonCommand, Lang, StateSnapshot, MODE_ADAPTIVE, MODE_ANC, MODE_OFF, MODE_TRANSPARENCY,
};
use tokio::sync::mpsc::UnboundedSender;

/// What the user does with the icon.
pub enum Click {
    Toggle,
    Run(DaemonCommand),
    Quit,
}

pub struct Tray {
    clicks: UnboundedSender<Click>,
    tip: String,
    hidden: bool,
}

/// Made from the app's icon: 32-bit ARGB, as the tray takes it.
const ICONS: [(i32, &[u8]); 2] =
    [(24, include_bytes!("../icons/24.argb")), (48, include_bytes!("../icons/48.argb"))];

impl Tray {
    /// It shows up as soon as there's a tray, even if that's later.
    pub async fn show(clicks: UnboundedSender<Click>) -> Option<Handle<Self>> {
        let tray = Self { clicks, tip: "PodStudio".into(), hidden: false };
        match tray.assume_sni_available(true).spawn().await {
            Ok(handle) => Some(handle),
            Err(err) => {
                eprintln!("[tray] {err}");
                None
            }
        }
    }

    fn click(&self, what: Click) {
        let _ = self.clicks.send(what);
    }
}

/// Sets what it says and whether it's there. Cheap when nothing changed.
pub async fn update(tray: &Option<Handle<Tray>>, shown: &mut (String, bool), tip: String, hidden: bool) {
    let now = (tip, hidden);
    if *shown == now {
        return;
    }
    shown.clone_from(&now);
    if let Some(tray) = tray {
        tray.update(|t| (t.tip, t.hidden) = now).await;
    }
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "podstudio".into()
    }

    fn title(&self) -> String {
        "PodStudio".into()
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        ICONS.map(|(size, data)| Icon { width: size, height: size, data: data.to_vec() }).into()
    }

    fn tool_tip(&self) -> ToolTip {
        ToolTip { title: self.tip.clone(), ..Default::default() }
    }

    fn status(&self) -> Status {
        if self.hidden { Status::Passive } else { Status::Active }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        self.click(Click::Toggle);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let lang = Lang::system();
        let mode = |mode| {
            item(lang.mode(mode), move |t| t.click(Click::Run(DaemonCommand::SetMode { mode })))
        };
        vec![
            item(lang.open(), |t| t.click(Click::Toggle)),
            MenuItem::Separator,
            mode(MODE_ANC),
            mode(MODE_TRANSPARENCY),
            mode(MODE_ADAPTIVE),
            mode(MODE_OFF),
            MenuItem::Separator,
            item(lang.quit(), |t| t.click(Click::Quit)),
        ]
    }
}

fn item(label: &str, act: impl Fn(&mut Tray) + Send + Sync + 'static) -> MenuItem<Tray> {
    StandardItem { label: label.into(), activate: Box::new(act), ..Default::default() }.into()
}

/// The headphones and their lowest battery.
pub fn tip(snap: &StateSnapshot) -> String {
    let Some(dev) = &snap.device else { return "PodStudio".into() };
    let name = dev.display_name();
    let text = match snap.aap.min_bud_battery() {
        _ if !dev.connected => format!("{name} · {}", Lang::system().not_connected()),
        Some(pct) => format!("{name} · {pct}%"),
        None => name,
    };
    // Some trays read it as markup, and anyone can name their headphones "A & B".
    text.replace('&', "+").replace(['<', '>'], "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_have_their_size() {
        for (size, data) in ICONS {
            assert_eq!(data.len() as i32, size * size * 4);
        }
    }
}
