//! Which of the optional parts are there, and starting `podstudio setup` to change that.

use crate::config;
#[cfg(windows)]
use crate::setup;
use podstudio_core::WindowsComponentsStatus;

/// The sound component in `drivers/windows-apo`.
pub const PODSTUDIO_APO_CLSID: &str = "{8F4B9A21-7C3E-4D1F-A82E-51C0D94A2001}";

/// Where an output says which effect goes over everything it plays: `PKEY_FX_ModeEffectClsid`.
pub const APO_MODE_EFFECT: &str = "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},6";

/// So that the rest compiles, and is tested, on other systems.
#[cfg(not(windows))]
mod setup {
    pub fn has_driver() -> bool {
        false
    }
    pub fn has_sound() -> bool {
        false
    }
}

/// Returns the status of all Windows system components for the Settings UI.
pub fn status(active_endpoint_id: &str, kmdf_active: bool) -> WindowsComponentsStatus {
    WindowsComponentsStatus {
        kmdf_available: setup::has_driver(),
        apo_available: setup::has_sound(),
        kmdf_installed: kmdf_active || is_kmdf_service_registered(),
        kmdf_active,
        apo_installed: is_apo_registered(),
        apo_attached: !active_endpoint_id.is_empty() && is_apo_attached_to(active_endpoint_id),
        test_signing_enabled: is_test_signing_enabled(),
        autostart_enabled: config::is_autostart_enabled(),
    }
}

#[cfg(windows)]
pub fn is_test_signing_enabled() -> bool {
    read_hklm_sz(
        r"SYSTEM\CurrentControlSet\Control",
        "SystemStartOptions",
    )
    .is_some_and(|s| s.to_ascii_uppercase().contains("TESTSIGNING"))
}

#[cfg(not(windows))]
pub fn is_test_signing_enabled() -> bool {
    false
}

#[cfg(windows)]
pub fn is_kmdf_service_registered() -> bool {
    setup::has_driver_mark()
        || hklm_key_exists(r"SYSTEM\CurrentControlSet\Services\PodStudioAAP")
}

#[cfg(not(windows))]
pub fn is_kmdf_service_registered() -> bool {
    false
}

#[cfg(windows)]
pub fn is_apo_registered() -> bool {
    hklm_key_exists(&format!(r"SOFTWARE\Classes\CLSID\{PODSTUDIO_APO_CLSID}"))
}

#[cfg(not(windows))]
pub fn is_apo_registered() -> bool {
    false
}

/// Checks if our APO CLSID is attached in the endpoint's `FxProperties` registry key.
#[cfg(windows)]
pub fn is_apo_attached_to(endpoint_id: &str) -> bool {
    // Endpoint ID format: `{0.0.0.00000000}.{guid}`
    let Some(guid) = endpoint_id.rsplit('.').next() else {
        return false;
    };
    let fx_key = format!(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render\{guid}\FxProperties"
    );
    read_hklm_sz(&fx_key, APO_MODE_EFFECT)
        .is_some_and(|v| v.eq_ignore_ascii_case(PODSTUDIO_APO_CLSID))
}

#[cfg(not(windows))]
pub fn is_apo_attached_to(_endpoint_id: &str) -> bool {
    false
}

/// Runs `podstudio setup` as administrator. Windows asks the user first, and it goes on in a
/// window of its own.
#[cfg(windows)]
fn set_up(what: &str) -> bool {
    use windows::core::{w, HSTRING};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let Ok(me) = std::env::current_exe() else { return false };
    let args = HSTRING::from(format!("setup {what}"));
    let started = unsafe {
        ShellExecuteW(None, w!("runas"), &HSTRING::from(me.as_path()), &args, None, SW_SHOWNORMAL)
    };
    started.0 as isize > 32
}

#[cfg(not(windows))]
fn set_up(_what: &str) -> bool {
    false
}

pub fn install_driver() -> bool {
    set_up("driver")
}

pub fn uninstall_driver() -> bool {
    set_up("driver remove")
}

/// Puts the sound component in this output, and only in this one.
pub fn install_apo(endpoint_id: &str) -> bool {
    !endpoint_id.is_empty() && set_up(&format!("sound {endpoint_id}"))
}

/// Takes it out of wherever it was put.
pub fn uninstall_apo() -> bool {
    set_up("sound remove")
}

#[cfg(windows)]
fn hklm_key_exists(path: &str) -> bool {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ,
    };
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            &HSTRING::from(path),
            0,
            KEY_READ,
            &mut key,
        ) == ERROR_SUCCESS
        {
            let _ = RegCloseKey(key);
            true
        } else {
            false
        }
    }
}

#[cfg(windows)]
fn read_hklm_sz(path: &str, value_name: &str) -> Option<String> {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ,
        REG_VALUE_TYPE,
    };
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            &HSTRING::from(path),
            0,
            KEY_READ,
            &mut key,
        ) != ERROR_SUCCESS
        {
            return None;
        }
        let mut buf = [0u16; 512];
        let mut bytes = (buf.len() * 2) as u32;
        let mut kind = REG_VALUE_TYPE::default();
        let rc = RegQueryValueExW(
            key,
            &HSTRING::from(value_name),
            None,
            Some(&mut kind),
            Some(buf.as_mut_ptr().cast()),
            Some(&mut bytes),
        );
        let _ = RegCloseKey(key);
        if rc != ERROR_SUCCESS || bytes < 2 {
            return None;
        }
        let len = (bytes as usize / 2).min(buf.len());
        let s = String::from_utf16_lossy(&buf[..len]);
        Some(s.trim_end_matches('\0').to_string())
    }
}
