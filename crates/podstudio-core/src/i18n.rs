//! Text shown outside the web UI (tray menu, desktop notifications).
//!
//! The language follows the system. The UI has its own dictionary in
//! `apps/desktop/src/lib/i18n.ts`.

use crate::state::{MODE_ADAPTIVE, MODE_ANC, MODE_OFF, MODE_TRANSPARENCY};
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    Es,
    Ca,
}

impl Lang {
    /// From a locale such as `ca_ES.UTF-8` or `es-MX`. Unknown ones are English.
    pub fn from_tag(tag: &str) -> Self {
        match tag.split(['-', '_', '.']).next().unwrap_or("") {
            l if l.eq_ignore_ascii_case("es") => Self::Es,
            l if l.eq_ignore_ascii_case("ca") => Self::Ca,
            _ => Self::En,
        }
    }

    pub fn system() -> Self {
        static LANG: OnceLock<Lang> = OnceLock::new();
        *LANG.get_or_init(|| Self::from_tag(&sys_locale::get_locale().unwrap_or_default()))
    }

    fn pick(self, en: &'static str, es: &'static str, ca: &'static str) -> &'static str {
        match self {
            Self::En => en,
            Self::Es => es,
            Self::Ca => ca,
        }
    }

    pub fn open(self) -> &'static str {
        self.pick("Open PodStudio", "Abrir PodStudio", "Obre PodStudio")
    }
    pub fn quit(self) -> &'static str {
        self.pick("Quit PodStudio", "Salir de PodStudio", "Surt de PodStudio")
    }
    pub fn connected(self) -> &'static str {
        self.pick("Connected", "Conectados", "Connectats")
    }
    pub fn not_connected(self) -> &'static str {
        self.pick("Not connected", "Sin conexión", "Sense connexió")
    }
    pub fn low_battery(self, pct: u8) -> String {
        match self {
            Self::En => format!("Low battery: {pct}% left"),
            Self::Es => format!("Batería baja: queda un {pct} %"),
            Self::Ca => format!("Bateria baixa: queda un {pct} %"),
        }
    }
    pub fn low_case(self, pct: u8) -> String {
        match self {
            Self::En => format!("The case is low: {pct}% left"),
            Self::Es => format!("El estuche tiene poca batería: queda un {pct} %"),
            Self::Ca => format!("L'estoig té poca bateria: queda un {pct} %"),
        }
    }
    pub fn mode(self, mode: u8) -> &'static str {
        match mode {
            MODE_OFF => self.pick("Off", "Desactivado", "Desactivat"),
            MODE_ANC => self.pick(
                "Noise Cancellation",
                "Cancelación de ruido",
                "Cancel·lació de soroll",
            ),
            MODE_TRANSPARENCY => self.pick("Transparency", "Transparencia", "Transparència"),
            MODE_ADAPTIVE => self.pick("Adaptive", "Adaptativo", "Adaptatiu"),
            _ => "",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_language_from_locale() {
        assert_eq!(Lang::from_tag("ca_ES.UTF-8"), Lang::Ca);
        assert_eq!(Lang::from_tag("es-MX"), Lang::Es);
        assert_eq!(Lang::from_tag("en_US.UTF-8"), Lang::En);
        assert_eq!(Lang::from_tag("fr"), Lang::En);
        assert_eq!(Lang::from_tag("est"), Lang::En);
        assert_eq!(Lang::from_tag(""), Lang::En);
    }
}
