//! Native Windows Toast notifications via WinRT `ToastNotificationManager`.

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
    // Use the app AUMID (falls back cleanly when launched unpackaged).
    let aumid = HSTRING::from("app.podstudio.desktop");
    if let Ok(notifier) = ToastNotificationManager::CreateToastNotifierWithId(&aumid) {
        let _ = notifier.Show(&toast);
    }
}

#[cfg(not(windows))]
pub fn send_toast(_title: &str, _body: &str) {}
