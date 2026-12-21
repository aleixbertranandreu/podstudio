//! `podstudio-core` — OS-agnostic reverse-engineered Apple Accessory Protocol (AAP),
//! Apple Continuity BLE (`0x004C`) parser, full Apple/Beats hardware capability catalog,
//! Open-Core entitlements, and OpenTrack 6-DOF UDP head-tracking bridge.

pub mod aap;
pub mod ble;
pub mod entitlements;
pub mod models;
pub mod opentrack;
pub mod state;

pub use aap::{apply_packet, AAP_HEADER, AAP_PSM};
pub use ble::parse_apple_continuity;
pub use entitlements::{
    resolve_trial_start, unix_now, verify_license, Entitlements, FeatureGate, LicenseError,
    LicensePayload, LicenseTier,
};
pub use models::{
    lookup_by_ble_model_id, lookup_by_name, lookup_by_product_id, lookup_by_product_id_str,
    AppleModelSpec, ChipFamily, DeviceCapabilities, FormFactor, APPLE_ECOSYSTEM_CATALOG,
};
pub use opentrack::OpenTrackBridge;
pub use state::*;
