//! XDG paths, persistent config (`~/.config/podstudio/config.json`), and runtime state paths.

use podstudio_core::AppConfig;
use std::env;
use std::fs;
use std::path::PathBuf;

pub fn config_dir() -> PathBuf {
    if let Ok(xdg) = env::var("XDG_CONFIG_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("podstudio");
        }
    }
    let home = env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    PathBuf::from(home).join(".config").join("podstudio")
}

/// `~/.local/share/podstudio` (holds the second copy of the trial start).
pub fn data_dir() -> PathBuf {
    if let Ok(xdg) = env::var("XDG_DATA_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("podstudio");
        }
    }
    let home = env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    PathBuf::from(home).join(".local").join("share").join("podstudio")
}

pub fn trial_marker_file() -> PathBuf {
    data_dir().join("trial")
}

pub fn config_file() -> PathBuf {
    config_dir().join("config.json")
}

pub fn runtime_dir() -> PathBuf {
    if let Ok(xdg) = env::var("XDG_RUNTIME_DIR") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("podstudio");
        }
    }
    PathBuf::from("/tmp/podstudio")
}

pub fn state_file() -> PathBuf {
    runtime_dir().join("state.json")
}

pub fn sock_file() -> PathBuf {
    runtime_dir().join("cmd.sock")
}

pub fn load_config() -> AppConfig {
    if let Ok(raw) = fs::read_to_string(config_file()) {
        if let Ok(cfg) = serde_json::from_str::<AppConfig>(&raw) {
            return cfg;
        }
    }
    AppConfig::default()
}

pub fn save_config(cfg: &AppConfig) {
    let dir = config_dir();
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    if let Ok(data) = serde_json::to_string_pretty(cfg) {
        let target = config_file();
        let tmp = target.with_extension("json.tmp");
        if fs::write(&tmp, data).is_ok() {
            let _ = fs::rename(&tmp, &target);
        }
    }
}
