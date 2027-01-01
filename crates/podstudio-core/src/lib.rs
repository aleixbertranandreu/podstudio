//! `podstudio-core` — OS-agnostic reverse-engineered Apple Accessory Protocol (AAP),
//! Apple Continuity BLE (`0x004C`) parser, full Apple/Beats hardware capability catalog,
//! and an OpenTrack 6-DOF UDP head-tracking bridge.

pub mod aap;
pub mod ble;
pub mod failure;
pub mod heart;
pub mod i18n;
pub mod models;
pub mod motion;
pub mod opentrack;
pub mod panel;
pub mod proximity;
pub mod returning;
pub mod sharing;
pub mod state;
pub mod transparency;

pub use aap::{apply_packet, AAP_HEADER, AAP_PSM};
pub use ble::parse_apple_continuity;
pub use failure::Failure;
pub use i18n::Lang;
pub use models::{
    lookup_by_ble_model_id, lookup_by_name, lookup_by_product_id, lookup_by_product_id_str,
    AppleModelSpec, ChipFamily, DeviceCapabilities, FormFactor, APPLE_ECOSYSTEM_CATALOG,
};
pub use opentrack::OpenTrackBridge;
pub use panel::Panel;
pub use proximity::ProximityKeys;
pub use state::*;
