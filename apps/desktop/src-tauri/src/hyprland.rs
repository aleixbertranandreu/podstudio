//! Hyprland integration over its IPC socket.
//!
//! Hyprland ignores a floating window's own resize requests once it's
//! mapped, and re-centres it when it grows. The popover follows its content,
//! so on Hyprland it's resized through IPC and kept anchored to the screen
//! edge it's closest to (where the bar and tray are).

use serde_json::Value;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

fn socket() -> Option<PathBuf> {
    let sig = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok()?;
    let runtime = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
    [PathBuf::from(runtime).join("hypr"), PathBuf::from("/tmp/hypr")]
        .into_iter()
        .map(|dir| dir.join(&sig).join(".socket.sock"))
        .find(|p| p.exists())
}

pub fn is_running() -> bool {
    socket().is_some()
}

fn request(cmd: &str) -> Option<String> {
    let mut stream = UnixStream::connect(socket()?).ok()?;
    stream.set_read_timeout(Some(Duration::from_millis(500))).ok()?;
    stream.write_all(cmd.as_bytes()).ok()?;
    let mut out = String::new();
    stream.read_to_string(&mut out).ok()?;
    Some(out)
}

/// Returns true when this process's window titled `title` is currently mapped.
pub fn is_mapped(title: &str) -> bool {
    let Some(clients) = request("j/clients").and_then(|r| serde_json::from_str::<Value>(&r).ok()) else {
        return false;
    };
    let pid = std::process::id() as u64;
    clients.as_array().into_iter().flatten().any(|c| {
        c["pid"].as_u64() == Some(pid) && c["title"].as_str() == Some(title) && c["mapped"] == true
    })
}

/// Tells Hyprland to add nothing of its own to a window that draws everything itself:
/// its animation, border and shadow would show around the transparent part. Lasts until
/// the configuration is reloaded; docs/hyprland.md has the same rules.
pub fn leave_alone(title: &str) {
    let rules = [
        "float",
        "pin",
        "noanim",
        "noborder",
        "noshadow",
        "noblur",
        "noinitialfocus",
        "opacity 1 override 1 override",
    ];
    let rules: String = rules
        .iter()
        .map(|r| format!("keyword windowrule {r}, title:^({title})$;"))
        .collect();
    let _ = request(&format!("[[BATCH]]{rules}"));
}

/// Moves this process's window to the bottom centre of its monitor, above any bar.
/// Returns false when the window isn't mapped yet.
pub fn place_at_bottom(title: &str) -> bool {
    let json = |cmd| request(cmd).and_then(|r| serde_json::from_str::<Value>(&r).ok());
    let pid = std::process::id() as u64;
    let clients = json("j/clients").unwrap_or_default();
    let Some(client) = clients.as_array().into_iter().flatten().find(|c| {
        c["pid"].as_u64() == Some(pid) && c["title"].as_str() == Some(title) && c["mapped"] == true
    }) else {
        return false;
    };
    let monitors = json("j/monitors").unwrap_or_default();
    let Some(m) = monitors.as_array().into_iter().flatten().find(|m| m["id"] == client["monitor"])
    else {
        return false;
    };
    let num = |v: &Value| v.as_f64().unwrap_or(0.0);
    let scale = m["scale"].as_f64().filter(|s| *s > 0.0).unwrap_or(1.0);
    // Turned a quarter: Hyprland reports the size before rotating.
    let turned = m["transform"].as_u64().unwrap_or(0) % 2 == 1;
    let (mw, mh) = if turned { ("height", "width") } else { ("width", "height") };
    // `reserved` is left, top, right, bottom.
    let x = num(&m["x"]) + (num(&m[mw]) / scale - num(&client["size"][0])) / 2.0;
    let y = num(&m["y"]) + num(&m[mh]) / scale - num(&m["reserved"][3]) - num(&client["size"][1]);
    let address = client["address"].as_str().unwrap_or_default();
    request(&format!(
        "dispatch movewindowpixel exact {} {},address:{address}",
        x.round(),
        y.round()
    ))
    .is_some()
}

/// Resizes this process's window titled `title` to `w`×`h` logical pixels.
/// Returns false when the window isn't mapped yet.
pub fn fit(title: &str, w: f64, h: f64) -> bool {
    let Some(clients) = request("j/clients").and_then(|r| serde_json::from_str::<Value>(&r).ok()) else {
        return false;
    };
    let pid = std::process::id() as u64;
    let Some(client) = clients.as_array().into_iter().flatten().find(|c| {
        c["pid"].as_u64() == Some(pid) && c["title"].as_str() == Some(title) && c["mapped"] == true
    }) else {
        return false;
    };
    let address = client["address"].as_str().unwrap_or_default();
    let num = |v: &Value, i: usize| v[i].as_f64().unwrap_or(0.0);
    let (x, y, old_h) = (num(&client["at"], 0), num(&client["at"], 1), num(&client["size"], 1));
    let (w, h) = (w.round(), h.round());

    // Keep the edge nearest the screen edge in place.
    let mut new_y = y;
    if let Some(monitors) = request("j/monitors").and_then(|r| serde_json::from_str::<Value>(&r).ok()) {
        if let Some(m) = monitors
            .as_array()
            .into_iter()
            .flatten()
            .find(|m| m["id"] == client["monitor"])
        {
            let scale = m["scale"].as_f64().filter(|s| *s > 0.0).unwrap_or(1.0);
            let top = m["y"].as_f64().unwrap_or(0.0);
            let height = m["height"].as_f64().unwrap_or(0.0) / scale;
            if y + old_h / 2.0 > top + height / 2.0 {
                new_y = y + old_h - h;
            }
        }
    }
    request(&format!(
        "[[BATCH]]dispatch resizewindowpixel exact {w} {h},address:{address};\
         dispatch movewindowpixel exact {x} {new_y},address:{address}"
    ))
    .is_some()
}
