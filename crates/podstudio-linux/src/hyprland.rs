//! Hyprland integration over its IPC socket.
//!
//! Hyprland ignores a floating window's own resize requests once it's
//! mapped, and re-centres it when it grows. The popover follows its content,
//! so on Hyprland it's resized through IPC and kept anchored to the screen
//! edge it's closest to (where the bar and tray are).

use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

/// Titles of the windows in `tauri.conf.json`, which is how Hyprland knows them.
pub const WINDOW: &str = "PodStudio";
pub const POPUP: &str = "PodStudio Proximity";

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

/// How this Hyprland takes commands. It has changed twice.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Dialect {
    /// Up to 0.52: `windowrule float, title:…`.
    Old,
    /// 0.53 on: `windowrule match:title …, float on`.
    Match,
    /// The configuration is in Lua (0.55 on, and the only option in recent versions).
    Lua,
}

/// Minor version, from Hyprland's `version` reply ("0.57.2" is 57).
fn minor_version(reply: &str) -> Option<u32> {
    let json: Value = serde_json::from_str(reply).ok()?;
    let version = ["version", "tag"].iter().find_map(|k| json[*k].as_str().filter(|v| !v.is_empty()))?;
    let mut parts = version.trim_start_matches('v').split('.');
    match parts.next()?.parse::<u32>().ok()? {
        0 => parts.next()?.parse().ok(),
        _ => Some(u32::MAX),
    }
}

fn dialect() -> Dialect {
    static DIALECT: OnceLock<Dialect> = OnceLock::new();
    *DIALECT.get_or_init(|| {
        let minor = request("j/version").and_then(|r| minor_version(&r)).unwrap_or(0);
        if minor >= 55 && eval("return true") {
            Dialect::Lua
        } else if minor >= 53 {
            Dialect::Match
        } else {
            Dialect::Old
        }
    })
}

fn eval(lua: &str) -> bool {
    request(&format!("eval {lua}")).is_some_and(|r| r.trim() == "ok")
}

/// Commands that make Hyprland add nothing of its own to the window titled `title`.
fn bare_window_rules(dialect: Dialect, title: &str) -> String {
    match dialect {
        Dialect::Lua => format!(
            "eval hl.window_rule({{ name = \"podstudio-popup\", match = {{ title = \"^({title})$\" }}, \
             float = true, pin = true, no_anim = true, border_size = 0, no_shadow = true, \
             no_blur = true, no_initial_focus = true, opacity = \"1 override 1 override\" }})"
        ),
        Dialect::Match => format!(
            "keyword windowrule match:title ^({title})$, float on, pin on, no_anim on, \
             border_size 0, no_shadow on, no_blur on, no_initial_focus on, \
             opacity 1 override 1 override"
        ),
        Dialect::Old => {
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
            old_rules(&rules, title)
        }
    }
}

/// Commands for the popover titled `title`: it follows the size of its content, which a tiled
/// window can't. Animated, or with blur, what's left of the old size shows below it meanwhile.
fn popover_rules(dialect: Dialect, title: &str) -> String {
    match dialect {
        Dialect::Lua => format!(
            "eval hl.window_rule({{ name = \"podstudio-window\", match = {{ title = \"^({title})$\" }}, \
             float = true, no_anim = true, no_blur = true }})"
        ),
        Dialect::Match => format!(
            "keyword windowrule match:title ^({title})$, float on, no_anim on, no_blur on"
        ),
        Dialect::Old => old_rules(&["float", "noanim", "noblur"], title),
    }
}

fn old_rules(rules: &[&str], title: &str) -> String {
    let rules: String =
        rules.iter().map(|r| format!("keyword windowrule {r}, title:^({title})$;")).collect();
    format!("[[BATCH]]{rules}")
}

/// Command that moves or resizes a window: `action` is "move" or "resize".
fn place(dialect: Dialect, action: &str, x: f64, y: f64, address: &str) -> String {
    match dialect {
        Dialect::Lua => format!(
            "eval hl.dispatch(hl.dsp.window.{action}({{ x = {x}, y = {y}, window = \"address:{address}\" }}))"
        ),
        _ => format!("dispatch {action}windowpixel exact {x} {y},address:{address}"),
    }
}

/// Tells Hyprland how to treat both windows, now and each time it loads its configuration,
/// which forgets it. Where the popover goes is up to the user's own rules, and docs/hyprland.md
/// has some. The pop-up draws everything itself: Hyprland's animation, border and shadow would
/// show around the transparent part.
pub fn set_rules(popover: &'static str, popup: &'static str) {
    let set = move || {
        let _ = request(&popover_rules(dialect(), popover));
        let _ = request(&bare_window_rules(dialect(), popup));
    };
    // Listening first: nothing is missed in between.
    let events = socket().and_then(|s| UnixStream::connect(s.with_file_name(".socket2.sock")).ok());
    set();
    if let Some(events) = events {
        std::thread::spawn(move || {
            for line in BufReader::new(events).split(b'\n').map_while(Result::ok) {
                if line.starts_with(b"configreloaded") {
                    set();
                }
            }
        });
    }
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
    request(&place(dialect(), "move", x.round(), y.round(), address)).is_some()
}

/// Resizes this process's window titled `title` to `w`×`h` logical pixels. Returns true once
/// it has that size: call it again until then.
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
    if (num(&client["size"], 0), old_h) == (w, h) {
        return true;
    }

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
    let dialect = dialect();
    let _ = request(&format!(
        "[[BATCH]]{};{}",
        place(dialect, "resize", w, h, address),
        place(dialect, "move", x, new_y, address)
    ));
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_version() {
        assert_eq!(minor_version(r#"{"version":"0.51.1","tag":"v0.51.1"}"#), Some(51));
        assert_eq!(minor_version(r#"{"tag":"v0.57.2"}"#), Some(57));
        assert_eq!(minor_version(r#"{"version":"","tag":"v0.53.0-12-gabc"}"#), Some(53));
        assert_eq!(minor_version("unknown request"), None);
    }

    #[test]
    fn speaks_each_dialect() {
        assert_eq!(
            place(Dialect::Old, "move", 10.0, 20.0, "0xa"),
            "dispatch movewindowpixel exact 10 20,address:0xa"
        );
        assert_eq!(
            place(Dialect::Lua, "resize", 420.0, 400.0, "0xa"),
            "eval hl.dispatch(hl.dsp.window.resize({ x = 420, y = 400, window = \"address:0xa\" }))"
        );
        assert!(bare_window_rules(Dialect::Match, "A").starts_with("keyword windowrule match:title ^(A)$, float on"));
        assert!(popover_rules(Dialect::Match, "A").starts_with("keyword windowrule match:title ^(A)$, float on, no_anim on"));
        assert!(popover_rules(Dialect::Old, "A").starts_with("[[BATCH]]keyword windowrule float, title:^(A)$;"));
        assert!(bare_window_rules(Dialect::Old, "A").contains("keyword windowrule noanim, title:^(A)$;"));
    }
}
