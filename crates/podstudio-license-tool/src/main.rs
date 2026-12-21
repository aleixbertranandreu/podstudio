//! `podstudio-license` — maintainer tool for PodStudio Pro licenses.
//!
//! The signing key is a base64 Ed25519 seed, read from `$PODSTUDIO_SIGNING_KEY`
//! or `~/.config/podstudio-signing/license-signing.key`. It must never be
//! committed; the license issuer service holds the same value as a secret.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use ed25519_dalek::{Signer, SigningKey};
use podstudio_core::entitlements::{
    encode_license, unix_now, verify_license_with, LicensePayload, LICENSED_MAJOR,
};
use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "\
podstudio-license — PodStudio Pro license tool

USAGE:
  podstudio-license keygen                     Create the signing key (once)
  podstudio-license pubkey                     Print the public key for podstudio-core
  podstudio-license issue --name N --email E [--lid ID]
                                               Sign a license (support / manual sales)
  podstudio-license verify <LICENSE>           Check a license against the signing key

The signing key is read from $PODSTUDIO_SIGNING_KEY (base64 seed) or
~/.config/podstudio-signing/license-signing.key.";

fn key_path() -> PathBuf {
    let home = env::var("HOME")
        .or_else(|_| env::var("USERPROFILE"))
        .unwrap_or_else(|_| ".".into());
    PathBuf::from(home)
        .join(".config")
        .join("podstudio-signing")
        .join("license-signing.key")
}

fn load_key() -> Result<SigningKey, String> {
    let b64 = match env::var("PODSTUDIO_SIGNING_KEY") {
        Ok(v) if !v.trim().is_empty() => v,
        _ => fs::read_to_string(key_path()).map_err(|e| {
            format!(
                "can't read {}: {e} (run `keygen` first)",
                key_path().display()
            )
        })?,
    };
    let seed: [u8; 32] = STANDARD
        .decode(b64.trim())
        .map_err(|_| "signing key isn't valid base64".to_string())?
        .try_into()
        .map_err(|_| "signing key must be a 32-byte seed".to_string())?;
    Ok(SigningKey::from_bytes(&seed))
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn print_pubkey(key: &SigningKey) {
    let pk = key.verifying_key().to_bytes();
    let bytes: Vec<String> = pk.iter().map(|b| format!("0x{b:02x}")).collect();
    println!("base64: {}", STANDARD.encode(pk));
    println!(
        "rust:   pub const LICENSE_PUBLIC_KEY: [u8; 32] = [{}];",
        bytes.join(", ")
    );
}

fn run(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("keygen") => {
            let path = key_path();
            if path.exists() {
                return Err(format!(
                    "{} already exists; refusing to overwrite",
                    path.display()
                ));
            }
            let mut seed = [0u8; 32];
            getrandom::fill(&mut seed).map_err(|e| format!("no OS randomness: {e}"))?;
            let dir = path.parent().expect("key path has a parent");
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            fs::write(&path, STANDARD.encode(seed)).map_err(|e| e.to_string())?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
                    .map_err(|e| e.to_string())?;
                fs::set_permissions(&path, fs::Permissions::from_mode(0o600))
                    .map_err(|e| e.to_string())?;
            }
            println!(
                "Signing key written to {} (keep it secret, back it up).",
                path.display()
            );
            print_pubkey(&SigningKey::from_bytes(&seed));
            Ok(())
        }
        Some("pubkey") => {
            print_pubkey(&load_key()?);
            Ok(())
        }
        Some("issue") => {
            let name = flag(args, "--name").ok_or("--name is required")?;
            let email = flag(args, "--email").ok_or("--email is required")?;
            let iat = unix_now();
            let lid = flag(args, "--lid").unwrap_or_else(|| format!("manual_{iat}"));
            let key = load_key()?;
            let payload = LicensePayload {
                v: 1,
                lid,
                name,
                email,
                product: "pro".into(),
                major: LICENSED_MAJOR,
                iat,
            };
            println!("{}", encode_license(&payload, |b| key.sign(b).to_bytes()));
            Ok(())
        }
        Some("verify") => {
            let license = args.get(1).ok_or("pass the license to verify")?;
            let pk = load_key()?.verifying_key().to_bytes();
            let payload = verify_license_with(license, &pk).map_err(|e| e.to_string())?;
            println!(
                "valid: {} <{}> · {} · issued {}",
                payload.name, payload.email, payload.lid, payload.iat
            );
            Ok(())
        }
        _ => Err(USAGE.into()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
