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
            switches: if controls { switches(dev, aap, lang) } else { Vec::new() },
            labels,
        }
    }
}

fn batteries(dev: &BTDevice, aap: &AAPState, warn: u8, lang: Lang) -> Vec<Battery> {
    let battery = |id, label, info: &BatteryInfo| {
        info.level.map(|level| Battery {
            id,
            label,
            level,
            charging: info.charging,
            low: level <= warn && !info.charging,
            old: info.cached,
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

fn switches(dev: &BTDevice, aap: &AAPState, lang: Lang) -> Vec<Switch> {
    let caps = &dev.capabilities;
    // Until the headphones say how it is, there's nothing to show.
    let switch = |id, has: bool, label, on: Option<bool>| {
        on.filter(|_| has).map(|on| Switch { id, label, on })
    };
    [
        switch(
            "conversation",
            caps.has_conversation_awareness,
            lang.conversation(),
            aap.conversation_detect,
        ),
        switch(
            "personalized_volume",
            caps.has_adaptive_volume,
            lang.personalized_volume(),
            aap.adaptive_volume,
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
    fn everything_shown_can_be_asked_for() {
        let mut snap = snapshot("0x2027");
        snap.aap.adaptive_volume = Some(false);
        let p = Panel::new(&snap, Lang::En);
        assert!(p.modes.iter().all(|m| action(m.id).is_some()));
        assert_eq!(p.switches.len(), 2);
        assert!(p.switches.iter().all(|s| switch(s.id, true).is_some()));
        assert!(action("rename_device").is_none());
    }
}
