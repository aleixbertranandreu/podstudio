//! Windows' own notifications.

/// How Windows knows the app. The installer's shortcut has it too.
pub const APP_ID: &str = "app.podstudio.desktop";

/// Tells Windows the name and icon to show for the app's notifications, which it drops when it
/// doesn't know who they're from.
pub fn register() {
    let key = format!(r"Software\Classes\AppUserModelId\{APP_ID}");
    crate::config::set_user_value(&key, "DisplayName", "PodStudio");
    let icon = std::env::current_exe().ok().map(|me| me.with_file_name("podstudio.png"));
    if let Some(icon) = icon.filter(|path| path.exists()) {
        crate::config::set_user_value(&key, "IconUri", &icon.to_string_lossy());
    }
}

#[cfg(windows)]
pub fn send_toast(title: &str, body: &str) {
    use windows::core::HSTRING;
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};

    let escape = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };
    let xml = format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual></toast>",
        escape(title),
        escape(body)
    );
    let Ok(doc) = XmlDocument::new() else {
        return;
    };
    if doc.LoadXml(&HSTRING::from(xml)).is_err() {
        return;
    }
    let Ok(toast) = ToastNotification::CreateToastNotification(&doc) else {
        return;
    };
    let aumid = HSTRING::from(APP_ID);
    if let Ok(notifier) = ToastNotificationManager::CreateToastNotifierWithId(&aumid) {
        let _ = notifier.Show(&toast);
    }
}

#[cfg(not(windows))]
pub fn send_toast(_title: &str, _body: &str) {}
