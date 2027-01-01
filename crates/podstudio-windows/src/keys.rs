//! Proximity decryption keys stored per paired headphones in `%LOCALAPPDATA%\PodStudio\keys.json`.
//! Kept out of `config.json` so diagnostic exports never include private keys.

use crate::config;
use podstudio_core::ProximityKeys;
use std::collections::HashMap;
use std::fs;

pub type Keyring = HashMap<String, ProximityKeys>;

pub fn load() -> Keyring {
    fs::read_to_string(config::keys_file())
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn save(keys: &Keyring) {
    let target = config::keys_file();
    if let Some(dir) = target.parent() {
        if fs::create_dir_all(dir).is_err() {
            return;
        }
    }
    let tmp = target.with_extension("json.tmp");
    if let Ok(data) = serde_json::to_vec(keys) {
        if fs::write(&tmp, data).is_ok() {
            let _ = fs::rename(&tmp, &target);
        }
    }
}
