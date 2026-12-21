//! Desktop appearance from the XDG settings portal (GNOME, KDE and others).

use zbus::zvariant::{OwnedValue, Value};
use zbus::{Connection, Proxy};

/// The user's accent colour as sRGB bytes, or `None` when the desktop
/// doesn't publish one (the app then keeps its own accent).
pub async fn accent_color() -> Option<[u8; 3]> {
    let conn = Connection::session().await.ok()?;
    let proxy = Proxy::new(
        &conn,
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.Settings",
    )
    .await
    .ok()?;
    let value: OwnedValue = match proxy
        .call("ReadOne", &("org.freedesktop.appearance", "accent-color"))
        .await
    {
        Ok(v) => v,
        // Portals older than version 2 only have Read, which wraps the value once more.
        Err(_) => proxy
            .call("Read", &("org.freedesktop.appearance", "accent-color"))
            .await
            .ok()?,
    };
    rgb_from(&value)
}

fn rgb_from(value: &Value<'_>) -> Option<[u8; 3]> {
    match value {
        Value::Value(inner) => rgb_from(inner),
        Value::Structure(s) => {
            let mut out = [0u8; 3];
            let fields = s.fields();
            if fields.len() != 3 {
                return None;
            }
            for (slot, field) in out.iter_mut().zip(fields) {
                let Value::F64(c) = field else { return None };
                // Out-of-range values mean "unset" in the portal spec.
                if !(0.0..=1.0).contains(c) {
                    return None;
                }
                *slot = (c * 255.0).round() as u8;
            }
            Some(out)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::StructureBuilder;

    #[test]
    fn reads_portal_rgb() {
        let s = StructureBuilder::new()
            .add_field(0.207_f64)
            .add_field(0.518_f64)
            .add_field(0.894_f64)
            .build()
            .unwrap();
        assert_eq!(rgb_from(&Value::Structure(s)), Some([53, 132, 228]));
    }

    #[test]
    fn unset_accent_is_none() {
        let s = StructureBuilder::new()
            .add_field(-1.0_f64)
            .add_field(-1.0_f64)
            .add_field(-1.0_f64)
            .build()
            .unwrap();
        assert_eq!(rgb_from(&Value::Value(Box::new(Value::Structure(s)))), None);
    }
}
