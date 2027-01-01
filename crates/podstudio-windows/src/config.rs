//! Persistent config (`%APPDATA%\PodStudio\config.json`), runtime state
//! (`%LOCALAPPDATA%\PodStudio\state.json`), Named Pipe path, and Windows autostart.

use podstudio_core::AppConfig;
use std::env;
use std::fs;
use std::path::PathBuf;

/// Named pipe used by `podstudio.exe` CLI commands to talk to the running tray app.
pub const PIPE_NAME: &str = r"\\.\pipe\podstudio";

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

/// Registers or removes `PodStudio` in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
#[cfg(windows)]
pub fn set_autostart(enabled: bool) -> bool {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
        KEY_WRITE, REG_SZ,
    };

    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            &HSTRING::from(RUN_KEY),
            0,
            KEY_WRITE,
            &mut key,
        ) != ERROR_SUCCESS
        {
            return false;
        }
        let ok = if enabled {
            let exe = env::current_exe()
                .ok()
                .map(|p| p.with_file_name("podstudio.exe"))
                .filter(|p| p.exists())
                .or_else(|| env::current_exe().ok())
                .unwrap_or_else(|| PathBuf::from("podstudio.exe"));
            let cmd = format!("\"{}\" app --hidden", exe.display());
            let wide: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
            let bytes = std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * 2);
            RegSetValueExW(key, &HSTRING::from("PodStudio"), 0, REG_SZ, Some(bytes))
                == ERROR_SUCCESS
        } else {
            let rc = RegDeleteValueW(key, &HSTRING::from("PodStudio"));
            rc == ERROR_SUCCESS || rc.0 == 2 // ERROR_FILE_NOT_FOUND
        };
        let _ = RegCloseKey(key);
        ok
    }
}

#[cfg(not(windows))]
pub fn set_autostart(_enabled: bool) -> bool {
    false
}
