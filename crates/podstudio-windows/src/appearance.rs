//! Windows appearance: user accent colour and light/dark theme detection.

/// The accent colour as sRGB bytes.
#[cfg(windows)]
pub fn accent_color() -> Option<[u8; 3]> {
    use windows::UI::ViewManagement::{UIColorType, UISettings};
    let c = UISettings::new()
        .ok()?
        .GetColorValue(UIColorType::Accent)
        .ok()?;
    Some([c.R, c.G, c.B])
}

#[cfg(not(windows))]
pub fn accent_color() -> Option<[u8; 3]> {
    None
}

/// True when Windows apps are using dark mode (`AppsUseLightTheme == 0`).
#[cfg(windows)]
pub fn is_dark_theme() -> bool {
    read_personalize_dword("AppsUseLightTheme").is_none_or(|v| v == 0)
}

#[cfg(not(windows))]
pub fn is_dark_theme() -> bool {
    true
}

/// True when the Windows taskbar is using dark mode (`SystemUsesLightTheme == 0`).
#[cfg(windows)]
pub fn is_taskbar_dark() -> bool {
    read_personalize_dword("SystemUsesLightTheme").is_none_or(|v| v == 0)
}

#[cfg(not(windows))]
pub fn is_taskbar_dark() -> bool {
    true
}

#[cfg(windows)]
fn read_personalize_dword(value_name: &str) -> Option<u32> {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
        REG_DWORD, REG_VALUE_TYPE,
    };

    const SUBKEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            &HSTRING::from(SUBKEY),
            0,
            KEY_READ,
            &mut key,
        ) != ERROR_SUCCESS
        {
            return None;
        }
        let mut data = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        let mut kind = REG_VALUE_TYPE::default();
        let rc = RegQueryValueExW(
            key,
            &HSTRING::from(value_name),
            None,
            Some(&mut kind),
            Some((&mut data as *mut u32).cast()),
            Some(&mut size),
        );
        let _ = RegCloseKey(key);
        if rc == ERROR_SUCCESS && kind == REG_DWORD {
            Some(data)
        } else {
            None
        }
    }
}
