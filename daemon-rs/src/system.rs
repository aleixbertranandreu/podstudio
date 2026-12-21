use crate::models::{AppConfig, AudioStatus, BTDevice};
use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

pub fn runtime_dir() -> PathBuf {
    let base = env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
    PathBuf::from(base).join("podstudio")
}

pub fn state_file() -> PathBuf {
    runtime_dir().join("state.json")
}

pub fn sock_file() -> PathBuf {
    runtime_dir().join("cmd.sock")
}

pub fn config_path() -> PathBuf {
    let home = env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    PathBuf::from(home).join(".config/podstudio/config.json")
}

pub fn load_config() -> AppConfig {
    let p = config_path();
    fs::read_to_string(&p)
        .ok()
        .and_then(|s| serde_json::from_str::<AppConfig>(&s).ok())
        .unwrap_or_default()
}

pub fn save_config(cfg: &AppConfig) {
    let p = config_path();
    if let Some(parent) = p.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(cfg) {
        let tmp = p.with_extension("json.tmp");
        if fs::write(&tmp, json).is_ok() {
            let _ = fs::rename(&tmp, &p);
        }
    }
}

fn run_cmd(prog: &str, args: &[&str]) -> String {
    Command::new(prog)
        .args(args)
        .stderr(Stdio::null())
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .unwrap_or_default()
}

fn run_ok(prog: &str, args: &[&str]) -> bool {
    Command::new(prog)
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

pub fn list_paired_devices() -> Vec<BTDevice> {
    let mut out = run_cmd("bluetoothctl", &["devices", "Paired"]);
    if out.trim().is_empty() {
        out = run_cmd("bluetoothctl", &["devices"]);
    }
    let mut devs = Vec::new();
    for line in out.lines() {
        let s = line.trim();
        let Some(rest) = s.strip_prefix("Device ") else {
            continue;
        };
        if rest.len() < 18 {
            continue;
        }
        let mac = rest[..17].to_ascii_uppercase();
        let fallback_name = rest[18..].trim();
        if let Some(dev) = get_device_info(&mac, fallback_name) {
            devs.push(dev);
        }
    }
    devs.sort_by(|a, b| {
        (
            !a.connected,
            !a.is_apple(),
            !a.is_pro(),
            a.display_name().to_ascii_lowercase(),
        )
            .cmp(&(
                !b.connected,
                !b.is_apple(),
                !b.is_pro(),
                b.display_name().to_ascii_lowercase(),
            ))
    });
    devs
}

pub fn get_device_info(mac: &str, fallback_name: &str) -> Option<BTDevice> {
    let out = run_cmd("bluetoothctl", &["info", mac]);
    if out.trim().is_empty() || out.to_ascii_lowercase().contains("not available") {
        return None;
    }
    let mut dev = BTDevice {
        mac: mac.to_ascii_uppercase(),
        name: fallback_name.to_string(),
        ..Default::default()
    };
    for line in out.lines() {
        let s = line.trim();
        if let Some(v) = s.strip_prefix("Name:") {
            dev.name = v.trim().to_string();
        } else if let Some(v) = s.strip_prefix("Connected:") {
            dev.connected = v.trim().eq_ignore_ascii_case("yes");
        } else if let Some(v) = s.strip_prefix("Paired:") {
            dev.paired = v.trim().eq_ignore_ascii_case("yes");
        } else if let Some(v) = s.strip_prefix("Trusted:") {
            dev.trusted = v.trim().eq_ignore_ascii_case("yes");
        } else if let Some(v) = s.strip_prefix("Modalias:") {
            // Format: bluetooth:v004Cp2027d242F
            if let Some(vi) = v.find('v') {
                if let Some(pi) = v[vi + 1..].find('p') {
                    let vid = &v[vi + 1..vi + 1 + pi];
                    let after_p = &v[vi + 2 + pi..];
                    if vid.len() == 4 && after_p.len() >= 4 {
                        dev.vendor_id = vid.to_ascii_lowercase();
                        dev.product_id = format!("0x{}", after_p[..4].to_ascii_lowercase());
                    }
                }
            }
        }
    }
    Some(dev)
}

pub fn pick_device<'a>(devs: &'a [BTDevice], preferred_mac: &str) -> Option<&'a BTDevice> {
    if !preferred_mac.is_empty() {
        if let Some(d) = devs.iter().find(|d| d.mac.eq_ignore_ascii_case(preferred_mac)) {
            return Some(d);
        }
    }
    devs.iter()
        .find(|d| d.is_apple() && d.connected)
        .or_else(|| devs.iter().find(|d| d.is_apple() && d.is_pro()))
        .or_else(|| devs.iter().find(|d| d.is_apple()))
        .or_else(|| devs.first())
}

pub fn connect_device(mac: &str) -> Result<(), String> {
    let _ = run_ok("bluetoothctl", &["trust", mac]);
    let out = Command::new("bluetoothctl")
        .args(["connect", mac])
        .output()
        .map_err(|e| e.to_string())?;
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    if out.status.success() && combined.to_ascii_lowercase().contains("successful") {
        Ok(())
    } else {
        Err(combined.trim().to_string())
    }
}

pub fn disconnect_device(mac: &str) -> bool {
    run_ok("bluetoothctl", &["disconnect", mac])
}

fn parse_volume_pct(s: &str) -> Option<u8> {
    for tok in s.split_whitespace() {
        if let Some(num) = tok.strip_suffix('%') {
            if let Ok(v) = num.parse::<u16>() {
                return Some(v.min(150) as u8);
            }
        }
    }
    None
}

fn find_laptop_mic(sources_short: &str) -> String {
    let mut cands = Vec::new();
    for line in sources_short.lines() {
        let mut parts = line.split('\t');
        let _id = parts.next();
        let Some(name) = parts.next() else {
            continue;
        };
        let n = name.trim();
        if n.contains(".monitor") || n.to_ascii_lowercase().contains("bluez") {
            continue;
        }
        cands.push(n.to_string());
    }
    for pref in ["Mic1", "internal", "analog-stereo", "Mic"] {
        if let Some(found) = cands
            .iter()
            .find(|c| c.to_ascii_lowercase().contains(&pref.to_ascii_lowercase()))
        {
            return found.clone();
        }
    }
    cands.into_iter().next().unwrap_or_default()
}

pub fn get_autoswitch_headset() -> bool {
    run_cmd("wpctl", &["settings", "bluetooth.autoswitch-to-headset-profile"])
        .to_ascii_lowercase()
        .contains("value: true")
}

pub fn set_autoswitch_headset(enabled: bool) -> bool {
    run_ok(
        "wpctl",
        &[
            "settings",
            "--save",
            "bluetooth.autoswitch-to-headset-profile",
            if enabled { "true" } else { "false" },
        ],
    )
}

pub fn get_audio_status(mac: &str) -> AudioStatus {
    let mut st = AudioStatus::default();
    let mac_us = mac.to_ascii_uppercase().replace(':', "_");
    let target_card = format!("bluez_card.{mac_us}");

    // Cards & profiles
    let cards = run_cmd("pactl", &["list", "cards"]);
    for block in cards.split("Card #").skip(1) {
        if !block.contains(&format!("Name: {target_card}")) {
            continue;
        }
        st.card_name = target_card.clone();
        let mut in_profiles = false;
        for line in block.lines() {
            let s = line.trim();
            if s == "Profiles:" {
                in_profiles = true;
                continue;
            }
            if let Some(v) = s.strip_prefix("Active Profile:") {
                in_profiles = false;
                st.active_profile = v.trim().to_string();
                continue;
            }
            if s.starts_with("Ports:") {
                in_profiles = false;
                continue;
            }
            if in_profiles && s.contains("available: yes") {
                if let Some((pid, _)) = s.split_once(':') {
                    let id = pid.trim();
                    if id != "off" {
                        st.available_profiles.push(id.to_string());
                    }
                }
            }
        }
        break;
    }

    // Sinks
    let default_sink = run_cmd("pactl", &["get-default-sink"]).trim().to_string();
    let sinks_short = run_cmd("pactl", &["list", "short", "sinks"]);
    for line in sinks_short.lines() {
        let mut parts = line.split('\t');
        let _id = parts.next();
        if let Some(name) = parts.next() {
            let n = name.trim();
            if n.to_ascii_uppercase().contains(&mac_us) {
                st.sink_name = n.to_string();
                st.is_default_sink = n == default_sink;
                break;
            }
        }
    }
    if !st.sink_name.is_empty() {
        if let Some(v) = parse_volume_pct(&run_cmd("pactl", &["get-sink-volume", &st.sink_name])) {
            st.volume_pct = v;
        }
        st.muted = run_cmd("pactl", &["get-sink-mute", &st.sink_name])
            .to_ascii_lowercase()
            .contains("yes");
    }

    // Sources
    st.default_source = run_cmd("pactl", &["get-default-source"]).trim().to_string();
    let sources_short = run_cmd("pactl", &["list", "short", "sources"]);
    st.laptop_source_name = find_laptop_mic(&sources_short);
    for line in sources_short.lines() {
        let mut parts = line.split('\t');
        let _id = parts.next();
        if let Some(name) = parts.next() {
            let n = name.trim();
            if n.to_ascii_uppercase().contains(&mac_us) && !n.contains(".monitor") {
                st.source_name = n.to_string();
                st.is_default_source = n == st.default_source;
                break;
            }
        }
    }

    let active_mic = if st.in_mic_profile() && !st.source_name.is_empty() {
        st.source_name.clone()
    } else {
        st.default_source.clone()
    };
    if !active_mic.is_empty() {
        if let Some(v) = parse_volume_pct(&run_cmd("pactl", &["get-source-volume", &active_mic])) {
            st.mic_volume_pct = v;
        }
        st.mic_muted = run_cmd("pactl", &["get-source-mute", &active_mic])
            .to_ascii_lowercase()
            .contains("yes");
    }

    st.autoswitch_headset = get_autoswitch_headset();
    st
}

pub fn set_card_profile(card: &str, profile: &str) -> bool {
    !card.is_empty() && !profile.is_empty() && run_ok("pactl", &["set-card-profile", card, profile])
}

pub fn set_default_sink(sink: &str) -> bool {
    !sink.is_empty() && run_ok("pactl", &["set-default-sink", sink])
}

pub fn set_default_source(src: &str) -> bool {
    !src.is_empty() && run_ok("pactl", &["set-default-source", src])
}

pub fn set_sink_volume(sink: &str, pct: u8) -> bool {
    let v = format!("{}%", pct.min(100));
    !sink.is_empty() && run_ok("pactl", &["set-sink-volume", sink, &v])
}

pub fn set_source_volume(src: &str, pct: u8) -> bool {
    let v = format!("{}%", pct.min(100));
    !src.is_empty() && run_ok("pactl", &["set-source-volume", src, &v])
}

pub fn toggle_sink_mute(sink: &str) -> bool {
    !sink.is_empty() && run_ok("pactl", &["set-sink-mute", sink, "toggle"])
}

pub fn toggle_source_mute(src: &str) -> bool {
    !src.is_empty() && run_ok("pactl", &["set-source-mute", src, "toggle"])
}

pub fn switch_to_airpods_mic(mac: &str) -> Result<String, String> {
    let mut au = get_audio_status(mac);
    if au.card_name.is_empty() {
        return Err("AirPods audio card not found".into());
    }
    if !au.available_profiles.iter().any(|p| p.contains("headset")) {
        set_autoswitch_headset(true);
        thread::sleep(Duration::from_millis(600));
        au = get_audio_status(mac);
    }
    let target = au.best_hfp_profile();
    if !set_card_profile(&au.card_name, target) {
        return Err(format!("Could not switch profile to {target}"));
    }
    thread::sleep(Duration::from_millis(450));
    let au2 = get_audio_status(mac);
    if !au2.source_name.is_empty() {
        set_default_source(&au2.source_name);
    }
    Ok(target.to_string())
}

pub fn switch_to_laptop_mic(mac: &str) -> Result<String, String> {
    set_autoswitch_headset(false);
    let au = get_audio_status(mac);
    if !au.card_name.is_empty() {
        set_card_profile(&au.card_name, "a2dp-sink");
    }
    if !au.laptop_source_name.is_empty() {
        set_default_source(&au.laptop_source_name);
    }
    Ok("a2dp-sink".into())
}

pub fn get_playing_players() -> Vec<String> {
    let mut playing = Vec::new();
    for line in run_cmd("playerctl", &["-l"]).lines() {
        let name = line.trim();
        if name.is_empty() {
            continue;
        }
        let st = run_cmd("playerctl", &["-p", name, "status"]);
        if st.trim().eq_ignore_ascii_case("playing") {
            playing.push(name.to_string());
        }
    }
    playing
}

pub fn pause_players(players: &[String]) {
    for p in players {
        let _ = run_ok("playerctl", &["-p", p, "pause"]);
    }
}

pub fn resume_players(players: &[String]) {
    for p in players {
        let _ = run_ok("playerctl", &["-p", p, "play"]);
    }
}

pub fn notify(title: &str, body: &str) {
    let _ = Command::new("notify-send")
        .args(["-a", "PodStudio", "-i", "audio-headphones-symbolic", title, body])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

pub fn launch_auto_popup() {
    let home = env::var("HOME").unwrap_or_default();
    let local_bin = PathBuf::from(&home).join(".local/bin/podstudio");
    let prog = if local_bin.exists() {
        local_bin.to_string_lossy().into_owned()
    } else {
        "podstudio".to_string()
    };
    let _ = Command::new(prog)
        .arg("--popup")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}
