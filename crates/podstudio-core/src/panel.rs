//! What the panels of each desktop show, already decided and in the user's language, so that
//! all of them say the same and none has to know about models.
//!
//! It's a public format, described in `docs/panels.md`: add to it, but don't change what's
//! there without raising `VERSION`.

use crate::i18n::Lang;
use crate::state::{
    AAPState, BTDevice, BatteryInfo, DaemonCommand, StateSnapshot, MODE_ADAPTIVE, MODE_ANC,
    MODE_OFF, MODE_TRANSPARENCY,
};
use serde::Serialize;
use std::env;
use std::path::PathBuf;
use std::sync::OnceLock;

pub const VERSION: u32 = 1;

const MODES: [(&str, u8); 4] = [
    ("off", MODE_OFF),
    ("transparency", MODE_TRANSPARENCY),
    ("adaptive", MODE_ADAPTIVE),
    ("anc", MODE_ANC),
];

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Panel {
    pub version: u32,
    /// `none` (no headphones paired), `away`, `connecting` (here, but not talking yet) or
    /// `ready`.
    pub status: &'static str,
    pub name: String,
    pub model: String,
    /// `buds` or `headphones`.
    pub shape: &'static str,
    /// One line under the name.
    pub detail: String,
    /// The lowest earbud, for the bar.
    pub level: Option<u8>,
    pub low: bool,
    pub batteries: Vec<Battery>,
    pub modes: Vec<Mode>,
    pub strength: Option<Strength>,
    pub switches: Vec<Switch>,
    pub labels: Labels,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Battery {
    /// `left`, `right`, `case` or `headphones`.
    pub id: &'static str,
    pub label: &'static str,
    pub level: u8,
    pub charging: bool,
    pub low: bool,
    /// The last level known, not the one now.
    pub old: bool,
    /// A square PNG of that part of these headphones, if the panels' files are installed.
    pub picture: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Mode {
    pub id: &'static str,
    pub label: &'static str,
    pub active: bool,
}

/// How much noise Adaptive lets in, from 0 to 100. Only while it's the mode in use.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Strength {
    pub label: &'static str,
    /// What each end means.
    pub less: &'static str,
    pub more: &'static str,
    pub value: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Switch {
    pub id: &'static str,
    pub label: &'static str,
    pub on: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Labels {
    pub open: &'static str,
    pub connect: &'static str,
    pub connecting: &'static str,
    pub disconnect: &'static str,
    pub noise: &'static str,
}

impl Panel {
    pub fn new(snap: &StateSnapshot, lang: Lang) -> Self {
        let labels = Labels {
            open: lang.open(),
            connect: lang.connect(),
            connecting: lang.connecting(),
            disconnect: lang.disconnect(),
            noise: lang.noise_control(),
        };
        let Some(dev) = &snap.device else {
            return Self {
                version: VERSION,
                status: "none",
                name: "PodStudio".into(),
                model: String::new(),
                shape: "buds",
                detail: lang.no_headphones().into(),
                level: None,
                low: false,
                batteries: Vec::new(),
                modes: Vec::new(),
                strength: None,
                switches: Vec::new(),
                labels,
            };
        };
        let aap = &snap.aap;
        let ready = dev.connected && aap.aap_connected;
        let warn = snap.config.low_battery_warn;
        let level = aap.min_bud_battery().filter(|_| dev.connected);
        let controls = ready && snap.features.controls;
        let modes = if controls { modes(dev, aap, lang) } else { Vec::new() };
        let detail = match modes.iter().find(|m| m.active) {
            Some(mode) => mode.label,
            None if dev.connected => lang.connected(),
            None => lang.not_connected(),
        };
        Self {
            version: VERSION,
            status: match (dev.connected, aap.aap_connected) {
                (false, _) => "away",
                (true, false) => "connecting",
                (true, true) => "ready",
            },
            name: dev.display_name(),
            model: dev.model_name.clone(),
            shape: if dev.capabilities.single_battery { "headphones" } else { "buds" },
            detail: detail.into(),
            level,
            low: level.is_some_and(|l| l <= warn),
            batteries: batteries(dev, aap, warn, lang),
            strength: (controls
                && dev.capabilities.has_adaptive
                && aap.listening_mode == Some(MODE_ADAPTIVE))
            .then(|| Strength {
                label: lang.adaptive_level(),
                less: lang.less_noise(),
                more: lang.more_noise(),
                value: aap.auto_anc_strength.min(100),
            }),
            modes,
            switches: switches(dev, snap, controls, lang),
            labels,
        }
    }
}

/// Which of our pictures shows them. The same choice as the app's DeviceArt.tsx.
fn family(product_id: &str, one_piece: bool) -> &'static str {
    let id = product_id.trim_start_matches("0x").trim_start_matches("0X");
    match u16::from_str_radix(id, 16).unwrap_or(0) {
        0x2002 | 0x200F => "airpods",
        0x2013 | 0x2019 | 0x201B | 0x2036 | 0x2030 => "airpods_open",
        0x200E | 0x2014 | 0x2024 | 0x2027 => "airpods_pro",
        0x200A | 0x201F | 0x202D => "airpods_max",
        0x2012 | 0x202F => "beats_fit",
        0x2011 | 0x2016 | 0x2026 => "beats_buds",
        0x200B | 0x2028 | 0x201D => "powerbeats_pro",
        0x2003 | 0x2005 | 0x200D | 0x2010 => "beats_wired",
        0x2009 | 0x2017 => "beats_studio",
        0x2006 | 0x200C | 0x2025 => "beats_solo",
        _ if one_piece => "beats_studio",
        _ => "airpods_pro",
    }
}

/// Where the panels' pictures are, among the system's data folders and next to the program.
fn pictures() -> Option<&'static PathBuf> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| {
        let set = |var: &str| env::var_os(var).filter(|v| !v.is_empty());
        let own = set("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| set("HOME").map(|home| PathBuf::from(home).join(".local/share")));
        let near = env::current_exe().ok().and_then(|exe| Some(exe.parent()?.parent()?.join("share")));
        let system = set("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        own.into_iter()
            .chain(near)
            .chain(env::split_paths(&system))
            .map(|dir| dir.join("podstudio/devices"))
            .find(|dir| dir.is_absolute() && dir.is_dir())
    })
    .as_ref()
}

fn batteries(dev: &BTDevice, aap: &AAPState, warn: u8, lang: Lang) -> Vec<Battery> {
    let family = family(&dev.product_id, dev.capabilities.single_battery);
    let battery = |id, label, info: &BatteryInfo| {
        info.level.map(|level| Battery {
            id,
            label,
            level,
            charging: info.charging,
            low: level <= warn && !info.charging,
            old: info.cached,
            picture: pictures()
                .map(|dir| dir.join(format!("{family}-{id}.png")))
                .filter(|path| path.is_file())
                .and_then(|path| path.into_os_string().into_string().ok()),
        })
    };
    if dev.capabilities.single_battery {
        return battery("headphones", lang.battery(), &aap.left).into_iter().collect();
    }
    [
        battery("left", lang.left(), &aap.left),
        battery("right", lang.right(), &aap.right),
        battery("case", lang.case(), &aap.case).filter(|_| dev.capabilities.has_case_battery),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn modes(dev: &BTDevice, aap: &AAPState, lang: Lang) -> Vec<Mode> {
    let caps = &dev.capabilities;
    if !caps.has_anc {
        return Vec::new();
    }
    MODES
        .iter()
        .filter(|(_, mode)| match *mode {
            MODE_TRANSPARENCY => caps.has_transparency,
            MODE_ADAPTIVE => caps.has_adaptive,
            _ => true,
        })
        .map(|(id, mode)| Mode {
            id,
            label: lang.short_mode(*mode),
            active: aap.listening_mode == Some(*mode),
        })
        .collect()
}

fn switches(dev: &BTDevice, snap: &StateSnapshot, controls: bool, lang: Lang) -> Vec<Switch> {
    let (caps, aap) = (&dev.capabilities, &snap.aap);
    // Until the headphones say how it is, there's nothing to show.
    let switch = |id, has: bool, label, on: Option<bool>| {
        on.filter(|_| has).map(|on| Switch { id, label, on })
    };
    [
        switch(
            "conversation",
            controls && caps.has_conversation_awareness,
            lang.conversation(),
            aap.conversation_detect,
        ),
        switch(
            "personalized_volume",
            controls && caps.has_adaptive_volume,
            lang.personalized_volume(),
            aap.adaptive_volume,
        ),
        // Made here, for any headphones.
        switch(
            "spatial",
            dev.connected && snap.features.equalizer,
            lang.spatial(),
            Some(snap.config.spatial.enabled),
        ),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The command for what a panel asks: a mode, `cycle`, `connect` or `disconnect`.
pub fn action(name: &str) -> Option<DaemonCommand> {
    if let Some((_, mode)) = MODES.iter().find(|(id, _)| *id == name) {
        return Some(DaemonCommand::SetMode { mode: *mode });
    }
    match name {
        "cycle" => Some(DaemonCommand::CycleMode),
        "connect" => Some(DaemonCommand::Connect { mac: None }),
        "disconnect" => Some(DaemonCommand::Disconnect { mac: None }),
        _ => None,
    }
}

/// The command for one of the panel's switches.
pub fn switch(id: &str, enabled: bool) -> Option<DaemonCommand> {
    match id {
        "conversation" => Some(DaemonCommand::SetConversation { enabled }),
        "personalized_volume" => Some(DaemonCommand::SetAdaptiveVolume { enabled }),
        "spatial" => Some(DaemonCommand::SetSpatial { enabled: Some(enabled), follow: None }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::PlatformFeatures;

    fn snapshot(product_id: &str) -> StateSnapshot {
        let mut dev = BTDevice {
            name: "Mine".into(),
            product_id: product_id.into(),
            vendor_id: "004c".into(),
            connected: true,
            ..Default::default()
        };
        dev.hydrate_capabilities();
        StateSnapshot {
            device: Some(dev),
            aap: AAPState {
                aap_connected: true,
                left: BatteryInfo::from_percent(82, false),
                right: BatteryInfo::from_percent(15, false),
                case: BatteryInfo::from_percent(60, false).as_cached(1.0),
                listening_mode: Some(MODE_ADAPTIVE),
                auto_anc_strength: 40,
                conversation_detect: Some(true),
                ..Default::default()
            },
            features: PlatformFeatures { controls: true, ..Default::default() },
            ..Default::default()
        }
    }

    #[test]
    fn shows_what_the_model_has() {
        let p = Panel::new(&snapshot("0x2027"), Lang::En);
        assert_eq!((p.status, p.level, p.low), ("ready", Some(15), true));
        assert_eq!(p.detail, "Adaptive");
        let ids: Vec<_> = p.modes.iter().map(|m| m.id).collect();
        assert_eq!(ids, ["off", "transparency", "adaptive", "anc"]);
        assert_eq!(p.strength.unwrap().value, 40);
        assert_eq!(p.switches.len(), 1, "one that hasn't said how it is stays hidden");
        let old: Vec<_> = p.batteries.iter().map(|b| (b.id, b.low, b.old)).collect();
        assert_eq!(old, [("left", false, false), ("right", true, false), ("case", false, true)]);
    }

    #[test]
    fn one_piece_headphones_have_one_battery() {
        let max = Panel::new(&snapshot("0x200A"), Lang::En);
        assert_eq!(max.shape, "headphones");
        assert_eq!(max.batteries.len(), 1);
        assert!(!max.modes.iter().any(|m| m.id == "adaptive"));
        assert!(max.strength.is_none());
    }

    #[test]
    fn away_it_only_offers_to_connect() {
        let mut snap = snapshot("0x2027");
        snap.device.as_mut().unwrap().connected = false;
        snap.aap.aap_connected = false;
        let p = Panel::new(&snap, Lang::Es);
        assert_eq!((p.status, p.level), ("away", None));
        assert_eq!(p.detail, "Sin conexión");
        assert!(p.modes.is_empty() && p.switches.is_empty() && p.strength.is_none());
        assert_eq!(Panel::new(&StateSnapshot::default(), Lang::En).status, "none");
    }

    #[test]
    fn every_model_has_its_picture() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../panels/devices");
        for model in crate::models::APPLE_ECOSYSTEM_CATALOG.iter() {
            let id = format!("0x{:04X}", model.product_id);
            let dev = snapshot(&id).device.unwrap();
            let one = dev.capabilities.single_battery;
            let family = family(&id, one);
            for part in if one { &["headphones"][..] } else { &["left", "right", "case"] } {
                let path = format!("{dir}/{family}-{part}.png");
                assert!(std::path::Path::new(&path).is_file(), "{id}: {path}");
            }
        }
    }

    #[test]
    fn everything_shown_can_be_asked_for() {
        let mut snap = snapshot("0x2027");
        snap.aap.adaptive_volume = Some(false);
        snap.features.equalizer = true;
        let p = Panel::new(&snap, Lang::En);
        assert!(p.modes.iter().all(|m| action(m.id).is_some()));
        assert_eq!(p.switches.len(), 3);
        assert!(p.switches.iter().all(|s| switch(s.id, true).is_some()));
        assert!(action("rename_device").is_none());
    }
}
