//! Persistent config (`%APPDATA%\PodStudio\config.json`), runtime state
//! (`%LOCALAPPDATA%\PodStudio\state.json`), the name of the pipe, and starting with Windows.

use podstudio_core::AppConfig;
use std::env;
use std::fs;
use std::path::PathBuf;

/// Where the app listens to the `podstudio` command. Each user has their own.
pub fn pipe_name() -> String {
    let user: String = env::var("USERNAME")
        .unwrap_or_default()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect();
    format!(r"\\.\pipe\podstudio-{user}")
}

fn base(var: &str) -> PathBuf {
    env::var(var)
        .ok()
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir)
        .join("PodStudio")
}

pub fn config_dir() -> PathBuf {
    base("APPDATA")
}

pub fn runtime_dir() -> PathBuf {
    base("LOCALAPPDATA")
}

pub fn config_file() -> PathBuf {
    config_dir().join("config.json")
}

pub fn state_file() -> PathBuf {
    runtime_dir().join("state.json")
}

pub fn keys_file() -> PathBuf {
    runtime_dir().join("keys.json")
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

/// Checks whether PodStudio is registered in `HKCU\...\Run` to launch at Windows logon.
#[cfg(windows)]
pub fn is_autostart_enabled() -> bool {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
    };

    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            &HSTRING::from(RUN_KEY),
            0,
            KEY_READ,
            &mut key,
        ) != ERROR_SUCCESS
        {
            return false;
        }
        let mut len = 0u32;
        let exists = RegQueryValueExW(
            key,
            &HSTRING::from("PodStudio"),
            None,
            None,
            None,
            Some(&mut len),
        ) == ERROR_SUCCESS
            && len > 0;
        let _ = RegCloseKey(key);
        exists
    }
}

#[cfg(not(windows))]
pub fn is_autostart_enabled() -> bool {
    false
}

/// Starts PodStudio with Windows, in the tray, or stops doing it.
#[cfg(windows)]
pub fn set_autostart(enabled: bool) -> bool {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{RegDeleteKeyValueW, HKEY_CURRENT_USER};

    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    if !enabled {
        let gone = unsafe {
            RegDeleteKeyValueW(
                HKEY_CURRENT_USER,
                &HSTRING::from(RUN_KEY),
                &HSTRING::from("PodStudio"),
            )
        };
        return gone == ERROR_SUCCESS || gone == ERROR_FILE_NOT_FOUND;
    }
    let Ok(me) = env::current_exe() else { return false };
    // `podstudio.exe` belongs to the terminal, and would open one. The other starts it without.
    let window = me.with_file_name("podstudio-desktop.exe");
    let command = if window.exists() {
        format!("\"{}\" --hidden", window.display())
    } else {
        format!("\"{}\" app --hidden", me.display())
    };
    set_user_value(RUN_KEY, "PodStudio", &command)
}

#[cfg(not(windows))]
pub fn set_autostart(_enabled: bool) -> bool {
    false
}

/// Writes a text in the user's part of the registry.
#[cfg(windows)]
pub fn set_user_value(key: &str, name: &str, text: &str) -> bool {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};

    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            &HSTRING::from(name),
            REG_SZ.0,
            Some(wide.as_ptr().cast()),
            (wide.len() * 2) as u32,
        ) == ERROR_SUCCESS
    }
}

#[cfg(not(windows))]
pub fn set_user_value(_key: &str, _name: &str, _text: &str) -> bool {
    false
}
