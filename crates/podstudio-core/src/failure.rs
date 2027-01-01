//! Reasons a command can fail. The UI translates `code`; `error` is the
//! English text for the CLI and for logs.

use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    NoDevice,
    /// The control channel to the headphones isn't open (yet).
    NotReady,
    ConnectFailed,
    BluetoothOff,
    AudioFailed,
    MicFailed,
    EqFailed,
    SpatialFailed,
    InvalidValue,
    /// Changing the system's Bluetooth settings failed or was cancelled.
    LowEnergyFailed,
    /// Changing how the computer introduces itself failed or was cancelled.
    SharingFailed,
    /// The headphones never showed up ready to pair.
    PairingFailed,
    /// The headphones didn't show or take their Transparency settings.
    TransparencyFailed,
    /// Windows refused, or the user said no when it asked for permission.
    SystemFailed,
    Unsupported,
}

impl Failure {
    pub fn code(self) -> &'static str {
        match self {
            Self::NoDevice => "no_device",
            Self::NotReady => "not_ready",
            Self::ConnectFailed => "connect_failed",
            Self::BluetoothOff => "bluetooth_off",
            Self::AudioFailed => "audio_failed",
            Self::MicFailed => "mic_failed",
            Self::EqFailed => "eq_failed",
            Self::SpatialFailed => "spatial_failed",
            Self::InvalidValue => "invalid_value",
            Self::LowEnergyFailed => "low_energy_failed",
            Self::SharingFailed => "sharing_failed",
            Self::PairingFailed => "pairing_failed",
            Self::TransparencyFailed => "transparency_failed",
            Self::SystemFailed => "system_failed",
            Self::Unsupported => "unsupported",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::NoDevice => "No headphones available",
            Self::NotReady => "The headphones aren't ready yet",
            Self::ConnectFailed => "Couldn't connect to the headphones",
            Self::BluetoothOff => "Bluetooth is off",
            Self::AudioFailed => "The sound system didn't accept the change",
            Self::MicFailed => "Couldn't use the microphone",
            Self::EqFailed => "Couldn't start the equalizer",
            Self::SpatialFailed => "Couldn't start Spatial Audio",
            Self::InvalidValue => "That value isn't valid",
            Self::SharingFailed => "Couldn't change the Bluetooth settings",
            Self::PairingFailed => "The headphones didn't show up ready to pair",
            Self::TransparencyFailed => "The headphones didn't answer about Transparency",
            Self::LowEnergyFailed => "Bluetooth LE wasn't turned on",
            Self::SystemFailed => "Windows didn't accept the change",
            Self::Unsupported => "Not available on this system",
        }
    }

    pub fn to_json(self) -> Value {
        json!({ "ok": false, "code": self.code(), "error": self.message() })
    }
}
