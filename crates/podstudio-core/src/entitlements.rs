//! Clean Open-Core Free vs Pro entitlements layer.
//!
//! Zero invasive DRM or phone-home telemetry:
//! - Free (Open-Source Core): Full Linux AAP + BLE, Windows BLE driverless mode, Dark/Light UI,
//!   battery monitoring, ear detection, auto-pause, Waybar/Tray integration, mic switcher & test.
//! - Pro (Commercial Tier): 1-click WHQL-signed Windows KMDF AAP driver, 3D Head Tracking IMU &
//!   OpenTrack bridge, 5-band Audio EQ Studio, Custom Transparency Boost, Auto-Updater.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LicenseTier {
    #[default]
    Free,
    Pro,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeatureGate {
    WindowsKmdfAapDriver,
    HeadTrackingImu,
    OpenTrackBridge,
    CustomEqStudio,
    CustomTransparency,
    AutoUpdater,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entitlements {
    pub tier: LicenseTier,
    pub preview_unlocked: bool,
    pub features: Vec<FeatureGate>,
}

impl Default for Entitlements {
    fn default() -> Self {
        Self::from_key("")
    }
}

impl Entitlements {
    /// Evaluate entitlements from an offline license key or `PODSTUDIO_PRO_PREVIEW=1`.
    /// Valid Pro key format: `PODS-PRO-XXXX-XXXX-CC` where `CC` is a deterministic FNV-1a checksum.
    pub fn from_key(key: &str) -> Self {
        let env_preview = std::env::var("PODSTUDIO_PRO_PREVIEW")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);

        let valid_key = validate_offline_key(key);
        let is_pro = valid_key || env_preview;

        let features = if is_pro {
            vec![
                FeatureGate::WindowsKmdfAapDriver,
                FeatureGate::HeadTrackingImu,
                FeatureGate::OpenTrackBridge,
                FeatureGate::CustomEqStudio,
                FeatureGate::CustomTransparency,
                FeatureGate::AutoUpdater,
            ]
        } else {
            Vec::new()
        };

        Self {
            tier: if is_pro {
                LicenseTier::Pro
            } else {
                LicenseTier::Free
            },
            preview_unlocked: env_preview && !valid_key,
            features,
        }
    }

    pub fn has(&self, gate: FeatureGate) -> bool {
        self.tier == LicenseTier::Pro || self.features.contains(&gate)
    }
}

fn fnv1a_checksum(body: &str) -> u8 {
    let mut hash: u32 = 0x811C_9DC5;
    for b in body.as_bytes() {
        hash ^= *b as u32;
        hash = hash.wrapping_mul(0x0100_0193);
    }
    (hash & 0xFF) as u8
}

/// Generate a valid formatted offline key (used in tests & dev tooling).
pub fn generate_dev_key(segment_a: &str, segment_b: &str) -> String {
    let body = format!(
        "PODS-PRO-{}-{}",
        segment_a.to_ascii_uppercase(),
        segment_b.to_ascii_uppercase()
    );
    let check = fnv1a_checksum(&body);
    format!("{body}-{check:02X}")
}

pub fn validate_offline_key(key: &str) -> bool {
    let cleaned = key.trim().to_ascii_uppercase();
    let parts: Vec<&str> = cleaned.split('-').collect();
    if parts.len() != 5 || parts[0] != "PODS" || parts[1] != "PRO" {
        return false;
    }
    if parts[2].len() != 4 || parts[3].len() != 4 || parts[4].len() != 2 {
        return false;
    }
    let body = format!("PODS-PRO-{}-{}", parts[2], parts[3]);
    let expected = format!("{:02X}", fnv1a_checksum(&body));
    parts[4] == expected
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_license_key_roundtrip() {
        let key = generate_dev_key("2026", "AIRP");
        assert!(validate_offline_key(&key));
        let ent = Entitlements::from_key(&key);
        assert_eq!(ent.tier, LicenseTier::Pro);
        assert!(ent.has(FeatureGate::HeadTrackingImu));

        assert!(!validate_offline_key("PODS-PRO-2026-AIRP-00"));
        assert!(!validate_offline_key("INVALID"));
    }
}
