//! The headphones' proximity keys, kept in a file only this user can read.
//!
//! They're not in `config.json`, which people paste into bug reports.

use crate::config;
use podstudio_core::ProximityKeys;
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

/// By paired address.
pub type Keyring = HashMap<String, ProximityKeys>;

fn file() -> PathBuf {
    config::config_dir().join("keys.json")
}

pub fn load() -> Keyring {
    fs::read_to_string(file())
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn save(keys: &Keyring) {
    let _ = fs::create_dir_all(config::config_dir());
    let target = file();
    let tmp = target.with_extension("json.tmp");
    // The mode only applies to a file that's created here.
    let _ = fs::remove_file(&tmp);
    let written = serde_json::to_vec(keys).is_ok_and(|data| {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)
            .and_then(|mut f| f.write_all(&data))
            .is_ok()
    });
    if written {
        let _ = fs::rename(&tmp, &target);
    }
}
