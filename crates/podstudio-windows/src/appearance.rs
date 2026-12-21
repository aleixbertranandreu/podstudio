//! Windows appearance: the user's accent colour from Personalization settings.

/// The accent colour as sRGB bytes.
#[cfg(windows)]
pub fn accent_color() -> Option<[u8; 3]> {
    use windows::UI::ViewManagement::{UIColorType, UISettings};
    let c = UISettings::new().ok()?.GetColorValue(UIColorType::Accent).ok()?;
    Some([c.R, c.G, c.B])
}

#[cfg(not(windows))]
pub fn accent_color() -> Option<[u8; 3]> {
    None
}
