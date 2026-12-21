//! Volume, codec and microphone control through PipeWire (`pactl`, `wpctl`).

use podstudio_core::{AudioStatus, CodecOption, Failure};
use serde_json::Value;
use std::process::Command;

fn run_cmd(prog: &str, args: &[&str]) -> (i32, String) {
    match Command::new(prog).args(args).output() {
        Ok(out) => (
            out.status.code().unwrap_or(1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
        ),
        Err(_) => (127, String::new()),
    }
}

fn parse_volume_pct(obj: &Value) -> u8 {
    let Some(vols) = obj.get("volume").and_then(Value::as_object) else {
        return 0;
    };
    let mut vals = Vec::new();
    for ch in vols.values() {
        if let Some(vp) = ch.get("value_percent").and_then(Value::as_str) {
            if let Ok(n) = vp.trim_end_matches('%').trim().parse::<u8>() {
                vals.push(n);
            }
        }
    }
    if vals.is_empty() {
        0
    } else {
        (vals.iter().map(|&v| v as u32).sum::<u32>() / vals.len() as u32) as u8
    }
}

pub fn get_autoswitch_headset() -> bool {
    let (rc, out) = run_cmd("wpctl", &["settings"]);
    if rc != 0 {
        return false;
    }
    for line in out.lines() {
        if line.contains("bluetooth.autoswitch-to-headset-profile") {
            return line.to_ascii_lowercase().contains("true");
        }
    }
    false
}

pub fn set_autoswitch_headset(enabled: bool) -> bool {
    let val = if enabled { "true" } else { "false" };
    let (rc, _) = run_cmd(
        "wpctl",
        &[
            "settings",
            "--save",
            "bluetooth.autoswitch-to-headset-profile",
            val,
        ],
    );
    rc == 0
}

/// "High Fidelity Playback (A2DP Sink, codec AAC)" → "AAC".
fn a2dp_codec(description: &str) -> Option<String> {
    let codec = description.split_once("(A2DP Sink, codec ")?.1;
    Some(codec.trim_end_matches(')').to_string())
}

pub fn get_audio_status(mac: &str) -> AudioStatus {
    let mut au = AudioStatus {
        autoswitch_headset: get_autoswitch_headset(),
        ..Default::default()
    };
    let mac_u = mac.to_ascii_uppercase().replace(':', "_");
    let card_target = format!("bluez_card.{mac_u}");

    let (rc, out) = run_cmd("pactl", &["-f", "json", "list", "cards"]);
    if rc == 0 {
        if let Ok(cards) = serde_json::from_str::<Vec<Value>>(&out) {
            for c in cards {
                if c.get("name").and_then(Value::as_str) == Some(card_target.as_str()) {
                    au.card_name = card_target.clone();
                    au.active_profile = c
                        .get("active_profile")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    if let Some(profs) = c.get("profiles").and_then(Value::as_object) {
                        for (k, v) in profs {
                            if v.get("available").and_then(Value::as_bool).unwrap_or(true) {
                                au.available_profiles.push(k.clone());
                                let desc = v.get("description").and_then(Value::as_str);
                                if let Some(label) = desc.and_then(a2dp_codec) {
                                    au.codecs.push(CodecOption {
                                        profile: k.clone(),
                                        label,
                                    });
                                }
                            }
                        }
                    }
                    break;
                }
            }
        }
    }

    let (_, def_sink) = run_cmd("pactl", &["get-default-sink"]);
    let def_sink = def_sink.trim().to_string();
    let (_, def_src) = run_cmd("pactl", &["get-default-source"]);
    let def_src = def_src.trim().to_string();
    au.default_source = def_src.clone();

    let (rc, out) = run_cmd("pactl", &["-f", "json", "list", "sinks"]);
    if rc == 0 {
        if let Ok(sinks) = serde_json::from_str::<Vec<Value>>(&out) {
            for s in sinks {
                let name = s.get("name").and_then(Value::as_str).unwrap_or("");
                if name.contains(&mac_u) {
                    au.sink_name = name.to_string();
                    au.is_default_sink = name == def_sink;
                    au.muted = s.get("mute").and_then(Value::as_bool).unwrap_or(false);
                    au.volume_pct = parse_volume_pct(&s);
                    break;
                }
            }
        }
    }

    let (rc, out) = run_cmd("pactl", &["-f", "json", "list", "sources"]);
    if rc == 0 {
        if let Ok(sources) = serde_json::from_str::<Vec<Value>>(&out) {
            for s in &sources {
                let name = s.get("name").and_then(Value::as_str).unwrap_or("");
                if name.contains(".monitor") {
                    continue;
                }
                if name.contains(&mac_u) {
                    au.source_name = name.to_string();
                    au.is_default_source = name == def_src;
                    au.mic_muted = s.get("mute").and_then(Value::as_bool).unwrap_or(false);
                    au.mic_volume_pct = parse_volume_pct(s);
                } else if au.laptop_source_name.is_empty() && name.starts_with("alsa_input.") {
                    au.laptop_source_name = name.to_string();
                }
            }
            if au.source_name.is_empty() {
                for s in &sources {
                    let name = s.get("name").and_then(Value::as_str).unwrap_or("");
                    if name == def_src {
                        au.mic_muted = s.get("mute").and_then(Value::as_bool).unwrap_or(false);
                        au.mic_volume_pct = parse_volume_pct(s);
                        break;
                    }
                }
            }
        }
    }

    au
}

pub fn set_card_profile(card_name: &str, profile: &str) -> bool {
    if card_name.is_empty() {
        return false;
    }
    run_cmd("pactl", &["set-card-profile", card_name, profile]).0 == 0
}

pub fn set_default_sink(sink_name: &str) -> bool {
    if sink_name.is_empty() {
        return false;
    }
    run_cmd("pactl", &["set-default-sink", sink_name]).0 == 0
}

pub fn set_default_source(source_name: &str) -> bool {
    if source_name.is_empty() {
        return false;
    }
    run_cmd("pactl", &["set-default-source", source_name]).0 == 0
}

pub fn set_sink_volume(sink_name: &str, pct: u8) -> bool {
    if sink_name.is_empty() {
        return false;
    }
    let arg = format!("{}%", pct.min(100));
    run_cmd("pactl", &["set-sink-volume", sink_name, &arg]).0 == 0
}

pub fn toggle_sink_mute(sink_name: &str) -> bool {
    if sink_name.is_empty() {
        return false;
    }
    run_cmd("pactl", &["set-sink-mute", sink_name, "toggle"]).0 == 0
}

pub fn set_source_volume(source_name: &str, pct: u8) -> bool {
    if source_name.is_empty() {
        return false;
    }
    let arg = format!("{}%", pct.min(150));
    run_cmd("pactl", &["set-source-volume", source_name, &arg]).0 == 0
}

pub fn toggle_source_mute(source_name: &str) -> bool {
    if source_name.is_empty() {
        return false;
    }
    run_cmd("pactl", &["set-source-mute", source_name, "toggle"]).0 == 0
}

/// Headphones send their own, older volume just after a new stream opens. Set ours
/// and correct it if it moves during the first second.
fn hold_volume(sink_name: &str, pct: u8) {
    let want = format!(" {pct}% ");
    for _ in 0..8 {
        if !run_cmd("pactl", &["get-sink-volume", sink_name]).1.contains(&want) {
            set_sink_volume(sink_name, pct);
        }
        std::thread::sleep(std::time::Duration::from_millis(120));
    }
}

/// Changes the stereo codec. The system builds a new output for it, with whatever
/// volume it remembers, so put back the volume and the default output.
pub fn change_codec(mac: &str, profile: &str) -> bool {
    let before = get_audio_status(mac);
    if before.active_profile == profile {
        return true;
    }
    if !set_card_profile(&before.card_name, profile) {
        return false;
    }
    for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        let now = get_audio_status(mac);
        if now.active_profile == profile && !now.sink_name.is_empty() {
            if before.is_default_sink {
                set_default_sink(&now.sink_name);
            }
            if !before.in_mic_profile() && !before.sink_name.is_empty() {
                hold_volume(&now.sink_name, before.volume_pct);
            }
            return true;
        }
    }
    false
}

/// Switches to call mode, the only one where Bluetooth headphones have a microphone.
pub fn use_headphone_mic(mac: &str) -> Result<(), Failure> {
    let au = get_audio_status(mac);
    if !set_card_profile(&au.card_name, au.best_hfp_profile()) {
        return Err(Failure::MicFailed);
    }
    std::thread::sleep(std::time::Duration::from_millis(450));
    let au = get_audio_status(mac);
    if !set_default_source(&au.source_name) {
        return Err(Failure::MicFailed);
    }
    set_default_sink(&au.sink_name);
    Ok(())
}

/// Back to stereo, with the codec that was in use, and the computer's microphone.
pub fn use_computer_mic(mac: &str, a2dp_profile: Option<&str>) -> Result<(), Failure> {
    let au = get_audio_status(mac);
    if au.in_mic_profile() {
        let profile = a2dp_profile
            .filter(|p| au.available_profiles.iter().any(|a| a == p))
            .unwrap_or("a2dp-sink");
        if !set_card_profile(&au.card_name, profile) {
            return Err(Failure::AudioFailed);
        }
        std::thread::sleep(std::time::Duration::from_millis(350));
    }
    let au = get_audio_status(mac);
    set_default_sink(&au.sink_name);
    if !set_default_source(&au.laptop_source_name) {
        return Err(Failure::MicFailed);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_codec_from_profile_description() {
        let codec = |d| a2dp_codec(d);
        assert_eq!(
            codec("High Fidelity Playback (A2DP Sink, codec AAC)").as_deref(),
            Some("AAC")
        );
        assert_eq!(
            codec("High Fidelity Playback (A2DP Sink, codec SBC-XQ)").as_deref(),
            Some("SBC-XQ")
        );
        assert_eq!(codec("Headset Head Unit (HSP/HFP, codec mSBC)"), None);
    }
}
