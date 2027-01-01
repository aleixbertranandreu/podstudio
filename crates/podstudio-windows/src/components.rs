//! Inspection and 1-click UAC installation of optional Windows components:
//! - `PodStudioAAP.sys` (KMDF Bluetooth L2CAP driver for full AAP control)
//! - `PodStudioAPO.dll` (Core Audio APO for Spatial Audio + 5-band EQ)
//! - Windows Test-Signing detection (`TESTSIGNING` in `SystemStartOptions`)

use crate::config;
use podstudio_core::WindowsComponentsStatus;

/// COM CLSID of `PodStudioAPO.dll` (`drivers/windows-apo`).
pub const PODSTUDIO_APO_CLSID: &str = "{8F4B9A21-7C3E-4D1F-A82E-51C0D94A2001}";

/// Returns the status of all Windows system components for the Settings UI.
pub fn status(active_endpoint_id: &str, kmdf_active: bool) -> WindowsComponentsStatus {
    WindowsComponentsStatus {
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
    hklm_key_exists(r"SYSTEM\CurrentControlSet\Services\PodStudioAAP")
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
    // PKEY_FX_StreamEffectClsid = {D04E05A6-594B-4FB6-A80D-01AF5EED7D1D},5
    // PKEY_FX_ModeEffectClsid   = {D04E05A6-594B-4FB6-A80D-01AF5EED7D1D},6
    for val in [
        "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},5",
        "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},6",
    ] {
        if read_hklm_sz(&fx_key, val)
            .is_some_and(|v| v.eq_ignore_ascii_case(PODSTUDIO_APO_CLSID))
        {
            return true;
        }
    }
    false
}

#[cfg(not(windows))]
pub fn is_apo_attached_to(_endpoint_id: &str) -> bool {
    false
}

/// Launches the bundled elevated PowerShell helper script via UAC (`ShellExecuteW("runas")`).
#[cfg(windows)]
pub fn run_helper_script(script_name: &str, extra_args: &str) -> bool {
    use std::path::PathBuf;
    use windows::core::HSTRING;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let script_path = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("scripts").join(script_name)))
        .filter(|p| p.exists())
        .or_else(|| {
            let p = PathBuf::from("scripts").join(script_name);
            p.exists().then_some(p)
        });
    let Some(script) = script_path else {
        return false;
    };
    let params = format!(
        "-NoProfile -ExecutionPolicy Bypass -File \"{}\" {}",
        script.display(),
        extra_args
    );
    let verb = HSTRING::from("runas");
    let file = HSTRING::from("powershell.exe");
    let args = HSTRING::from(params);
    unsafe {
        let h = ShellExecuteW(None, &verb, &file, &args, None, SW_SHOWNORMAL);
        (h.0 as isize) > 32
    }
}

#[cfg(not(windows))]
pub fn run_helper_script(_script_name: &str, _extra_args: &str) -> bool {
    false
}

pub fn install_driver_elevated() -> bool {
    run_helper_script("install-driver.ps1", "")
}

pub fn install_apo_elevated(endpoint_id: &str) -> bool {
    let arg = if endpoint_id.is_empty() {
        String::new()
    } else {
        format!("-EndpointId \"{}\"", endpoint_id.replace('"', ""))
    };
    run_helper_script("install-apo.ps1", &arg)
}

pub fn uninstall_apo_elevated(endpoint_id: &str) -> bool {
    let arg = if endpoint_id.is_empty() {
        "-Uninstall".to_string()
    } else {
        format!("-Uninstall -EndpointId \"{}\"", endpoint_id.replace('"', ""))
    };
    run_helper_script("install-apo.ps1", &arg)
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
