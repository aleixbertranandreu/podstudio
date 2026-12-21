//! Persistent config (`%APPDATA%\PodStudio\config.json`) and the second copy of the
//! trial start (`%LOCALAPPDATA%\PodStudio\trial`).

use podstudio_core::AppConfig;
use std::env;
use std::fs;
use std::path::PathBuf;

fn base(var: &str) -> PathBuf {
    env::var(var)
        .ok()
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir)
        .join("PodStudio")
}

pub fn config_file() -> PathBuf {
    base("APPDATA").join("config.json")
}

pub fn trial_marker_file() -> PathBuf {
    base("LOCALAPPDATA").join("trial")
}

pub fn load_config() -> AppConfig {
    fs::read_to_string(config_file())
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn save_config(cfg: &AppConfig) {
    let target = config_file();
    if let Some(dir) = target.parent() {
        if fs::create_dir_all(dir).is_err() {
            return;
        }
    }
    if let Ok(data) = serde_json::to_string_pretty(cfg) {
        let tmp = target.with_extension("json.tmp");
        if fs::write(&tmp, data).is_ok() {
            let _ = fs::rename(&tmp, &target);
        }
    }
}
