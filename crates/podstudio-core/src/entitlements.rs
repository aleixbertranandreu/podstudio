//! Free / Trial / Pro entitlements with offline, signed licenses.
//!
//! No DRM and no phone-home: a license is a small JSON payload signed with
//! Ed25519 by the PodStudio license issuer. The app only holds the public key
//! and verifies offline.
//!
//! - **Free** (forever): full Linux AAP + BLE, Windows battery / pop-up / ear
//!   detection / audio and mic control.
//! - **Pro** (one-time purchase, all 2.x releases): Windows full control
//!   through the PodStudio driver, equalizer, head tracking + OpenTrack,
//!   conversation boost.
//! - **Trial**: every Pro feature for 30 days from first launch.
//!
//! License format: `PS2-<base64url(payload JSON)>.<base64url(signature)>`.
//! The signature covers the exact payload bytes, so no canonical JSON is needed.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::fs;
use std::path::Path;

/// Prefix of every PodStudio 2.x license.
pub const LICENSE_PREFIX: &str = "PS2-";
/// Major version a license must cover to unlock this build.
pub const LICENSED_MAJOR: u32 = 2;
/// Length of the free trial.
pub const TRIAL_DAYS: u64 = 30;
const DAY: u64 = 86_400;

/// Production license public key (Ed25519). The private half never leaves the issuer.
pub const LICENSE_PUBLIC_KEY: [u8; 32] = [
    0x98, 0x70, 0x4a, 0xdc, 0xb5, 0xe5, 0xe9, 0x72, 0xe6, 0x43, 0x46, 0x8f, 0xcf, 0x43, 0x96, 0x3c,
    0x02, 0xab, 0x86, 0x7e, 0x53, 0xaa, 0x9e, 0x80, 0xf9, 0xeb, 0xa3, 0x0a, 0x70, 0x82, 0x54, 0x69,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LicenseTier {
    #[default]
    Free,
    Trial,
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

const PRO_FEATURES: [FeatureGate; 6] = [
    FeatureGate::WindowsKmdfAapDriver,
    FeatureGate::HeadTrackingImu,
    FeatureGate::OpenTrackBridge,
    FeatureGate::CustomEqStudio,
    FeatureGate::CustomTransparency,
    FeatureGate::AutoUpdater,
];

/// Signed contents of a license.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LicensePayload {
    /// Payload format version.
    pub v: u8,
    /// License id (the Stripe Checkout Session id for store purchases).
    pub lid: String,
    pub name: String,
    pub email: String,
    pub product: String,
    /// Major app version covered by this license.
    pub major: u32,
    /// Issued at (unix seconds).
    pub iat: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LicenseError {
    /// Not something that looks like a PodStudio license.
    Malformed,
    /// Well formed, but not signed by PodStudio (or edited).
    BadSignature,
    /// Signed, but for another product.
    WrongProduct,
    /// Signed, but for another major version.
    WrongVersion { licensed: u32 },
}

impl fmt::Display for LicenseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed => write!(f, "That doesn't look like a PodStudio license key."),
            Self::BadSignature => write!(f, "That license key isn't valid."),
            Self::WrongProduct => write!(f, "That license is for a different product."),
            Self::WrongVersion { licensed } => write!(
                f,
                "That license is for PodStudio {licensed}. This is PodStudio {LICENSED_MAJOR}."
            ),
        }
    }
}

impl std::error::Error for LicenseError {}

/// Verifies a license against the production public key.
pub fn verify_license(key: &str) -> Result<LicensePayload, LicenseError> {
    verify_license_with(key, &LICENSE_PUBLIC_KEY)
}

/// Verifies a license against `public_key` (tests and tooling use their own keys).
pub fn verify_license_with(
    key: &str,
    public_key: &[u8; 32],
) -> Result<LicensePayload, LicenseError> {
    // Keys are often pasted from emails: ignore whitespace and line breaks.
    let compact: String = key.chars().filter(|c| !c.is_whitespace()).collect();
    let body = compact
        .strip_prefix(LICENSE_PREFIX)
        .ok_or(LicenseError::Malformed)?;
    let (payload_b64, sig_b64) = body.split_once('.').ok_or(LicenseError::Malformed)?;
    let payload_bytes = URL_SAFE_NO_PAD
        .decode(payload_b64)
        .map_err(|_| LicenseError::Malformed)?;
    let sig_bytes: [u8; 64] = URL_SAFE_NO_PAD
        .decode(sig_b64)
        .map_err(|_| LicenseError::Malformed)?
        .try_into()
        .map_err(|_| LicenseError::Malformed)?;

    let verifying_key =
        VerifyingKey::from_bytes(public_key).map_err(|_| LicenseError::BadSignature)?;
    verifying_key
        .verify(&payload_bytes, &Signature::from_bytes(&sig_bytes))
        .map_err(|_| LicenseError::BadSignature)?;

    let payload: LicensePayload =
        serde_json::from_slice(&payload_bytes).map_err(|_| LicenseError::Malformed)?;
    if payload.product != "pro" {
        return Err(LicenseError::WrongProduct);
    }
    if payload.major != LICENSED_MAJOR {
        return Err(LicenseError::WrongVersion {
            licensed: payload.major,
        });
    }
    Ok(payload)
}

/// Encodes a signed license. `sign` returns the Ed25519 signature of the payload bytes.
pub fn encode_license(payload: &LicensePayload, sign: impl FnOnce(&[u8]) -> [u8; 64]) -> String {
    let bytes = serde_json::to_vec(payload).expect("license payload serializes");
    let signature = sign(&bytes);
    format!(
        "{LICENSE_PREFIX}{}.{}",
        URL_SAFE_NO_PAD.encode(&bytes),
        URL_SAFE_NO_PAD.encode(signature)
    )
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entitlements {
    pub tier: LicenseTier,
    /// Whole days left in the trial (Trial tier only).
    pub trial_days_left: Option<u32>,
    /// True once a trial has run out without a license.
    pub trial_expired: bool,
    /// Buyer name from a valid license (Pro tier only).
    pub licensed_to: Option<String>,
    /// Why the stored key was rejected, if one is stored and invalid.
    pub license_error: Option<String>,
    /// Pro unlocked by `PODSTUDIO_PRO_PREVIEW=1` (development).
    pub preview_unlocked: bool,
    pub features: Vec<FeatureGate>,
}

impl Default for Entitlements {
    fn default() -> Self {
        Self::evaluate("", None, 0)
    }
}

impl Entitlements {
    /// Works out what this install may use, from the stored license key and
    /// trial start (unix seconds), at time `now` (unix seconds).
    pub fn evaluate(license_key: &str, trial_started: Option<u64>, now: u64) -> Self {
        Self::evaluate_with(license_key, trial_started, now, &LICENSE_PUBLIC_KEY)
    }

    pub fn evaluate_with(
        license_key: &str,
        trial_started: Option<u64>,
        now: u64,
        public_key: &[u8; 32],
    ) -> Self {
        let mut out = Self {
            tier: LicenseTier::Free,
            trial_days_left: None,
            trial_expired: false,
            licensed_to: None,
            license_error: None,
            preview_unlocked: false,
            features: Vec::new(),
        };

        if !license_key.trim().is_empty() {
            match verify_license_with(license_key, public_key) {
                Ok(payload) => {
                    out.tier = LicenseTier::Pro;
                    out.licensed_to = Some(if payload.name.trim().is_empty() {
                        payload.email
                    } else {
                        payload.name
                    });
                    out.features = PRO_FEATURES.to_vec();
                    return out;
                }
                Err(e) => out.license_error = Some(e.to_string()),
            }
        }

        if let Some(start) = trial_started {
            match trial_days_left(start, now) {
                Some(days) => {
                    out.tier = LicenseTier::Trial;
                    out.trial_days_left = Some(days);
                    out.features = PRO_FEATURES.to_vec();
                    return out;
                }
                None => out.trial_expired = true,
            }
        }

        let preview = std::env::var("PODSTUDIO_PRO_PREVIEW")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        if preview {
            out.tier = LicenseTier::Pro;
            out.preview_unlocked = true;
            out.features = PRO_FEATURES.to_vec();
        }
        out
    }

    pub fn has(&self, gate: FeatureGate) -> bool {
        self.features.contains(&gate)
    }

    /// Error message for commands that need `gate`.
    pub fn require(&self, gate: FeatureGate) -> Result<(), String> {
        if self.has(gate) {
            Ok(())
        } else if self.trial_expired {
            Err("Your trial has ended. Get PodStudio Pro to keep using this.".into())
        } else {
            Err("This is a PodStudio Pro feature.".into())
        }
    }
}

/// Days left in a trial started at `start`, or `None` once it has ended.
/// A clock set to before the trial began counts as ended, so it can't be
/// rewound to extend it (a few minutes of drift are tolerated).
pub fn trial_days_left(start: u64, now: u64) -> Option<u32> {
    if now + 600 < start {
        return None;
    }
    let elapsed = now.saturating_sub(start);
    let total = TRIAL_DAYS * DAY;
    if elapsed >= total {
        return None;
    }
    Some((total - elapsed).div_ceil(DAY) as u32)
}

/// Resolves when this install's trial started, keeping a second copy in
/// `marker` (outside the config file) so deleting one doesn't reset it.
/// The earliest known start wins; the first call starts the trial at `now`.
pub fn resolve_trial_start(config_value: Option<u64>, marker: &Path, now: u64) -> u64 {
    let from_marker = fs::read_to_string(marker)
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok());
    let start = [config_value, from_marker]
        .into_iter()
        .flatten()
        .min()
        .unwrap_or(now);
    if from_marker != Some(start) {
        if let Some(dir) = marker.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let _ = fs::write(marker, start.to_string());
    }
    start
}

/// Seconds since the unix epoch.
pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn test_key() -> SigningKey {
        SigningKey::from_bytes(&[7u8; 32])
    }

    fn payload(major: u32, product: &str) -> LicensePayload {
        LicensePayload {
            v: 1,
            lid: "cs_test_123".into(),
            name: "Ada Lovelace".into(),
            email: "ada@example.com".into(),
            product: product.into(),
            major,
            iat: 1_800_000_000,
        }
    }

    fn issue(p: &LicensePayload, key: &SigningKey) -> String {
        encode_license(p, |bytes| key.sign(bytes).to_bytes())
    }

    #[test]
    fn production_public_key_is_usable() {
        assert!(VerifyingKey::from_bytes(&LICENSE_PUBLIC_KEY).is_ok());
        assert_ne!(LICENSE_PUBLIC_KEY, [0u8; 32]);
    }

    #[test]
    fn valid_license_round_trips() {
        let key = test_key();
        let token = issue(&payload(2, "pro"), &key);
        let pk = key.verifying_key().to_bytes();
        assert_eq!(verify_license_with(&token, &pk), Ok(payload(2, "pro")));
    }

    #[test]
    fn whitespace_from_emails_is_ignored() {
        let key = test_key();
        let token = issue(&payload(2, "pro"), &key);
        let wrapped = format!("  {}\n{}  ", &token[..40], &token[40..]);
        let pk = key.verifying_key().to_bytes();
        assert!(verify_license_with(&wrapped, &pk).is_ok());
    }

    #[test]
    fn tampered_payload_is_rejected() {
        let key = test_key();
        let token = issue(&payload(2, "pro"), &key);
        let (head, sig) = token.split_once('.').unwrap();
        let mut forged = payload(2, "pro");
        forged.name = "Mallory".into();
        let forged_b64 = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&forged).unwrap());
        let forged_token = format!("{LICENSE_PREFIX}{forged_b64}.{sig}");
        assert_ne!(head, &forged_token[..head.len()]);
        let pk = key.verifying_key().to_bytes();
        assert_eq!(
            verify_license_with(&forged_token, &pk),
            Err(LicenseError::BadSignature)
        );
    }

    #[test]
    fn other_signers_are_rejected() {
        let token = issue(&payload(2, "pro"), &SigningKey::from_bytes(&[9u8; 32]));
        let pk = test_key().verifying_key().to_bytes();
        assert_eq!(
            verify_license_with(&token, &pk),
            Err(LicenseError::BadSignature)
        );
    }

    #[test]
    fn other_versions_and_products_are_rejected() {
        let key = test_key();
        let pk = key.verifying_key().to_bytes();
        assert_eq!(
            verify_license_with(&issue(&payload(3, "pro"), &key), &pk),
            Err(LicenseError::WrongVersion { licensed: 3 })
        );
        assert_eq!(
            verify_license_with(&issue(&payload(2, "other"), &key), &pk),
            Err(LicenseError::WrongProduct)
        );
    }

    #[test]
    fn garbage_is_malformed() {
        let pk = test_key().verifying_key().to_bytes();
        for bad in [
            "",
            "hello",
            "PS2-",
            "PS2-abc",
            "PS2-abc.def",
            "PODS-PRO-2026-AIRP-4F",
        ] {
            assert_eq!(
                verify_license_with(bad, &pk),
                Err(LicenseError::Malformed),
                "{bad}"
            );
        }
    }

    #[test]
    fn license_unlocks_pro_and_names_the_buyer() {
        let key = test_key();
        let pk = key.verifying_key().to_bytes();
        let ent = Entitlements::evaluate_with(&issue(&payload(2, "pro"), &key), None, 0, &pk);
        assert_eq!(ent.tier, LicenseTier::Pro);
        assert_eq!(ent.licensed_to.as_deref(), Some("Ada Lovelace"));
        assert!(ent.has(FeatureGate::CustomEqStudio));
        assert!(ent.require(FeatureGate::HeadTrackingImu).is_ok());
    }

    #[test]
    fn trial_counts_down_then_ends() {
        let pk = test_key().verifying_key().to_bytes();
        let start = 1_800_000_000;

        let day1 = Entitlements::evaluate_with("", Some(start), start + 60, &pk);
        assert_eq!(day1.tier, LicenseTier::Trial);
        assert_eq!(day1.trial_days_left, Some(30));
        assert!(day1.has(FeatureGate::CustomEqStudio));

        let last = Entitlements::evaluate_with("", Some(start), start + 29 * DAY + 1, &pk);
        assert_eq!(last.trial_days_left, Some(1));

        let ended = Entitlements::evaluate_with("", Some(start), start + 30 * DAY, &pk);
        assert_eq!(ended.tier, LicenseTier::Free);
        assert!(ended.trial_expired);
        assert!(!ended.has(FeatureGate::CustomEqStudio));
        assert!(ended
            .require(FeatureGate::CustomEqStudio)
            .unwrap_err()
            .contains("trial has ended"));
    }

    #[test]
    fn rewinding_the_clock_ends_the_trial() {
        let start = 1_800_000_000;
        assert_eq!(trial_days_left(start, start - 2 * DAY), None);
        assert_eq!(trial_days_left(start, start - 60), Some(30));
    }

    #[test]
    fn invalid_key_keeps_the_trial_and_explains_why() {
        let pk = test_key().verifying_key().to_bytes();
        let start = 1_800_000_000;
        let ent = Entitlements::evaluate_with("PS2-nope.nope", Some(start), start, &pk);
        assert_eq!(ent.tier, LicenseTier::Trial);
        assert!(ent.license_error.is_some());
    }

    #[test]
    fn trial_start_survives_losing_either_copy() {
        let dir = std::env::temp_dir().join(format!("podstudio-trial-{}", std::process::id()));
        let marker = dir.join("trial");
        let _ = fs::remove_dir_all(&dir);

        // First launch starts the trial and writes the marker.
        assert_eq!(resolve_trial_start(None, &marker, 1000), 1000);
        // Config wiped: the marker keeps the original start.
        assert_eq!(resolve_trial_start(None, &marker, 5000), 1000);
        // Marker wiped: the config value restores it.
        fs::remove_file(&marker).unwrap();
        assert_eq!(resolve_trial_start(Some(1000), &marker, 9000), 1000);
        // Conflicting copies: the earliest wins.
        assert_eq!(resolve_trial_start(Some(500), &marker, 9000), 500);

        let _ = fs::remove_dir_all(&dir);
    }
}
