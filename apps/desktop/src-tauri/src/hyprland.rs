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
