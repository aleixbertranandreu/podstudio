//! Volume, codec and microphone control through PipeWire (`pactl`, `wpctl`).

use crate::away::NODE as AWAY;
use crate::mic::NODE as STEREO_MIC;
use podstudio_core::{AudioStatus, CodecOption, Failure};
use serde_json::Value;
use std::process::Command;

pub(crate) fn run_cmd(prog: &str, args: &[&str]) -> (i32, String) {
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

const AUTOSWITCH: &str = "bluetooth.autoswitch-to-headset-profile";

pub fn get_autoswitch_headset() -> bool {
    let (rc, out) = run_cmd("wpctl", &["settings", AUTOSWITCH]);
    rc == 0 && is_setting_on(&out)
}

/// `out` looks like "Value: true (Saved: false)".
fn is_setting_on(out: &str) -> bool {
    out.lines()
        .find_map(|l| l.trim().strip_prefix("Value:"))
        .is_some_and(|v| v.trim_start().starts_with("true"))
}

pub fn set_autoswitch_headset(enabled: bool) -> bool {
    let val = if enabled { "true" } else { "false" };
    let (rc, _) = run_cmd(
        "wpctl",
        &[
            "settings",
            "--save",
            AUTOSWITCH,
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
                    // They still are while they play from another device.
                    au.is_default_sink = name == def_sink || def_sink == AWAY;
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
                }
            }
            au.laptop_source_name = computer_mic(&sources, &def_src);
            au.stereo_mic = sources
                .iter()
                .any(|s| s.get("name").and_then(Value::as_str) == Some(STEREO_MIC));
            if au.source_name.is_empty() || def_src == STEREO_MIC {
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

    au.mic_on_headphones = au.in_mic_profile() || (au.stereo_mic && def_src == STEREO_MIC);
    au
}

/// The computer's own microphone: the one in use, or else the first that has
/// something plugged in. Skips Bluetooth, monitors and empty jacks.
fn computer_mic(sources: &[Value], default: &str) -> String {
    let name = |s: &Value| s.get("name").and_then(Value::as_str).unwrap_or("").to_string();
    let usable: Vec<&Value> = sources
        .iter()
        .filter(|s| {
            let n = name(s);
            !n.starts_with("bluez") && n != STEREO_MIC && !n.ends_with(".monitor") && !n.is_empty()
        })
        .collect();
    let plugged = |s: &Value| {
        let active = s.get("active_port").and_then(Value::as_str);
        let ports = s.get("ports").and_then(Value::as_array);
        !ports.into_iter().flatten().any(|p| {
            p.get("name").and_then(Value::as_str) == active
                && p.get("availability").and_then(Value::as_str) == Some("not available")
        })
    };
    usable
        .iter()
        .find(|s| name(s) == default)
        .or_else(|| usable.iter().find(|s| plugged(s)))
        .or(usable.first())
        .map(|s| name(s))
        .unwrap_or_default()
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Playback {
    /// Something is playing, or was a few seconds ago.
    Active,
    Quiet,
}

/// The headphones' output and whether it's in use.
pub fn headphone_output(mac: &str) -> Option<(String, Playback)> {
    let (_, sinks) = run_cmd("pactl", &["list", "sinks", "short"]);
    find_output(&sinks, mac)
}

fn find_output(sinks: &str, mac: &str) -> Option<(String, Playback)> {
    let mac = mac.to_ascii_uppercase().replace(':', "_");
    let line = sinks.lines().find(|l| l.contains("bluez_output") && l.contains(&mac))?;
    let name = line.split('\t').nth(1)?.to_string();
    // "IDLE" still has the Bluetooth stream open; the system closes it after a few seconds.
    let quiet = line.trim_end().ends_with("SUSPENDED");
    Some((name, if quiet { Playback::Quiet } else { Playback::Active }))
}

/// Closes the headphones' Bluetooth stream while `change` runs. Apps keep playing: they
/// only hear a gap.
pub fn with_output_paused(sink_name: &str, change: impl FnOnce()) {
    run_cmd("pactl", &["suspend-sink", sink_name, "1"]);
    std::thread::sleep(std::time::Duration::from_millis(80));
    change();
    run_cmd("pactl", &["suspend-sink", sink_name, "0"]);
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
    // Usually two seconds or so.
    let ready = |a: &AudioStatus| a.active_profile == profile && !a.sink_name.is_empty();
    let Some(now) = (0..3).find_map(|_| wait_for(mac, ready)) else {
        // Refused, and maybe left in call mode: go back to how it was.
        if get_audio_status(mac).in_mic_profile() && !before.in_mic_profile() {
            let _ = use_computer_mic(mac, Some(&before.active_profile), None);
        }
        return false;
    };
    if before.is_default_sink {
        set_default_sink(&now.sink_name);
    }
    if !before.in_mic_profile() && !before.sink_name.is_empty() {
        hold_volume(&now.sink_name, before.volume_pct);
    }
    true
}

/// Waits for the system to finish building a profile's devices.
fn wait_for(mac: &str, ready: impl Fn(&AudioStatus) -> bool) -> Option<AudioStatus> {
    for _ in 0..30 {
        let au = get_audio_status(mac);
        if ready(&au) {
            return Some(au);
        }
        std::thread::sleep(std::time::Duration::from_millis(80));
    }
    None
}

/// The headphones' microphone, staying in stereo (or going back to it).
pub fn use_stereo_mic(mac: &str, a2dp: Option<&str>) -> Result<(), Failure> {
    use_computer_mic(mac, a2dp, Some(STEREO_MIC))
}

/// Switches to call mode, the only one where most Bluetooth headphones have a microphone.
pub fn use_headphone_mic(mac: &str) -> Result<(), Failure> {
    let au = get_audio_status(mac);
    if !au.in_mic_profile() && !set_card_profile(&au.card_name, au.best_hfp_profile()) {
        return Err(Failure::MicFailed);
    }
    let au = wait_for(mac, |a| {
        a.in_mic_profile() && !a.source_name.is_empty() && !a.sink_name.is_empty()
    })
    .ok_or(Failure::MicFailed)?;
    set_default_sink(&au.sink_name);
    if !set_default_source(&au.source_name) {
        return Err(Failure::MicFailed);
    }
    Ok(())
}

/// Back to stereo, with the codec that was in use, and to the computer's microphone
/// (`mic`, or a sensible one if it's gone).
pub fn use_computer_mic(mac: &str, a2dp: Option<&str>, mic: Option<&str>) -> Result<(), Failure> {
    let au = get_audio_status(mac);
    if au.in_mic_profile() {
        let profile = a2dp
            .filter(|p| au.available_profiles.iter().any(|a| a == p))
            .or(au.codecs.first().map(|c| c.profile.as_str()))
            .unwrap_or("a2dp-sink");
        if !set_card_profile(&au.card_name, profile) {
            return Err(Failure::AudioFailed);
        }
    }
    let au = wait_for(mac, |a| !a.in_mic_profile() && !a.sink_name.is_empty())
        .ok_or(Failure::AudioFailed)?;
    set_default_sink(&au.sink_name);
    // A computer without a microphone is fine: the headphones are back in stereo.
    if !mic.is_some_and(set_default_source) && !au.laptop_source_name.is_empty() {
        set_default_source(&au.laptop_source_name);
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

    #[test]
    fn never_picks_an_empty_jack_as_the_computer_mic() {
        let src = |name: &str, availability: &str| {
            serde_json::json!({
                "name": name, "active_port": "in",
                "ports": [{ "name": "in", "availability": availability }]
            })
        };
        let all = [
            src("alsa_output.pci.monitor", "available"),
            src("alsa_input.jack", "not available"),
            src("alsa_input.internal", "availability unknown"),
            src("alsa_input.usb", "available"),
            src("bluez_input.X", "available"),
            src(STEREO_MIC, "available"),
        ];
        assert_eq!(computer_mic(&all, "bluez_input.X"), "alsa_input.internal");
        assert_eq!(computer_mic(&all, "alsa_input.usb"), "alsa_input.usb", "keeps the user's choice");
        assert_eq!(computer_mic(&all[4..], "bluez_input.X"), "");
    }

    #[test]
    fn knows_when_the_headphones_are_quiet() {
        let list = |state: &str| {
            format!("53\talsa_output.pci\tPipeWire\ts32le 2ch 48000Hz\tRUNNING\n\
                     60\tbluez_output.AA_BB_CC_DD_EE_FF.1\tPipeWire\ts16le 2ch 48000Hz\t{state}\n")
        };
        let find = |state| find_output(&list(state), "aa:bb:cc:dd:ee:ff").unwrap();
        assert_eq!(find("RUNNING"), ("bluez_output.AA_BB_CC_DD_EE_FF.1".into(), Playback::Active));
        assert_eq!(find("IDLE").1, Playback::Active);
        assert_eq!(find("SUSPENDED").1, Playback::Quiet);
        assert_eq!(find_output(&list("RUNNING"), "00:00:00:00:00:00"), None);
    }

    #[test]
    fn reads_the_autoswitch_setting() {
        assert!(is_setting_on("Value: true (Saved: false)\n"));
        assert!(!is_setting_on("Value: false (Saved: true)\n"));
        assert!(!is_setting_on(""));
    }
}
