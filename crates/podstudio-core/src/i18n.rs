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
    pub fn connect(self) -> &'static str {
        self.pick("Connect", "Conectar", "Connecta")
    }
    pub fn connecting(self) -> &'static str {
        self.pick("Connecting…", "Conectando…", "Connectant…")
    }
    pub fn disconnect(self) -> &'static str {
        self.pick("Disconnect", "Desconectar", "Desconnecta")
    }
    pub fn no_headphones(self) -> &'static str {
        self.pick("No headphones yet", "Aún no hay auriculares", "Encara no hi ha auriculars")
    }
    pub fn noise_control(self) -> &'static str {
        self.pick("Noise control", "Control de ruido", "Control de soroll")
    }
    pub fn adaptive_level(self) -> &'static str {
        self.pick("Adaptive level", "Nivel adaptativo", "Nivell adaptatiu")
    }
    pub fn less_noise(self) -> &'static str {
        self.pick("Less noise", "Menos ruido", "Menys soroll")
    }
    pub fn more_noise(self) -> &'static str {
        self.pick("More noise", "Más ruido", "Més soroll")
    }
    pub fn battery(self) -> &'static str {
        self.pick("Battery", "Batería", "Bateria")
    }
    pub fn left(self) -> &'static str {
        self.pick("Left", "Izquierdo", "Esquerre")
    }
    pub fn right(self) -> &'static str {
        self.pick("Right", "Derecho", "Dret")
    }
    pub fn case(self) -> &'static str {
        self.pick("Case", "Estuche", "Estoig")
    }
    pub fn conversation(self) -> &'static str {
        self.pick("Conversation awareness", "Detección de conversación", "Detecció de conversa")
    }
    pub fn personalized_volume(self) -> &'static str {
        self.pick("Personalized volume", "Volumen personalizado", "Volum personalitzat")
    }
    pub fn spatial(self) -> &'static str {
        self.pick("Spatial Audio", "Audio espacial", "Àudio espacial")
    }
    pub fn not_running(self) -> &'static str {
        self.pick("PodStudio isn't running", "PodStudio no está abierto", "PodStudio no està obert")
    }
    /// The names in the app's own buttons.
    pub fn short_mode(self, mode: u8) -> &'static str {
        match mode {
            MODE_ANC => self.pick("Cancellation", "Cancelación", "Cancel·lació"),
            _ => self.mode(mode),
        }
    }
    pub fn shortcut_taken(self, keys: &str) -> String {
        match self {
            Self::En => format!("Another app already uses {keys}"),
            Self::Es => format!("Otra aplicación ya usa {keys}"),
            Self::Ca => format!("Una altra aplicació ja fa servir {keys}"),
        }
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
