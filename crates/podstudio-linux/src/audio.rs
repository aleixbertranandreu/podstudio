//! PipeWire / PulseAudio audio, codec, microphone, Anti-HFP, EQ filter-chain, and 3s Mic Test manager.

use podstudio_core::{AudioStatus, EqConfig};
use serde_json::Value;
use std::fs;
use std::path::PathBuf;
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

pub fn switch_to_airpods_mic(mac: &str) -> Result<String, String> {
    let au = get_audio_status(mac);
    if au.card_name.is_empty() {
        return Err("AirPods audio card not found".into());
    }
    let prof = au.best_hfp_profile();
    if !set_card_profile(&au.card_name, prof) {
        return Err(format!("Could not switch profile to {prof}"));
    }
    std::thread::sleep(std::time::Duration::from_millis(450));
    let au2 = get_audio_status(mac);
    if !au2.source_name.is_empty() {
        set_default_source(&au2.source_name);
    }
    if !au2.sink_name.is_empty() {
        set_default_sink(&au2.sink_name);
    }
    Ok(format!("AirPods Mic active ({})", au2.codec_label()))
}

pub fn switch_to_laptop_mic(mac: &str) -> Result<String, String> {
    let au = get_audio_status(mac);
    if !au.card_name.is_empty() {
        set_card_profile(&au.card_name, "a2dp-sink");
        std::thread::sleep(std::time::Duration::from_millis(350));
    }
    let au2 = get_audio_status(mac);
    if !au2.laptop_source_name.is_empty() {
        set_default_source(&au2.laptop_source_name);
    }
    if !au2.sink_name.is_empty() {
        set_default_sink(&au2.sink_name);
    }
    Ok(format!("Laptop Mic + Stereo {}", au2.codec_label()))
}

/// Write a PipeWire 5-band parametric EQ filter-chain drop-in config when EQ is enabled.
/// Non-destructive: writes under `~/.config/pipewire/pipewire.conf.d/99-podstudio-eq.conf`
/// and removes it cleanly when EQ is disabled.
pub fn sync_pipewire_eq(eq: &EqConfig) -> bool {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    let dir = PathBuf::from(home).join(".config/pipewire/pipewire.conf.d");
    let path = dir.join("99-podstudio-eq.conf");
    if !eq.enabled {
        let _ = fs::remove_file(&path);
        return true;
    }
    if fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let freqs = [60.0, 230.0, 910.0, 3600.0, 14000.0];
    let b = eq.bands_db;
    let conf = format!(
        r#"# Managed by PodStudio v2 — 5-Band Studio EQ
context.modules = [
  {{ name = libpipewire-module-filter-chain
    args = {{
      node.description = "PodStudio EQ"
      media.name = "PodStudio EQ"
      filter.graph = {{
        nodes = [
          {{ type = builtin name = eq_band_1 label = bq_lowshelf  control = {{ "Freq" = {:.1} "Q" = 0.7 "Gain" = {:.2} }} }}
          {{ type = builtin name = eq_band_2 label = bq_peaking   control = {{ "Freq" = {:.1} "Q" = 1.0 "Gain" = {:.2} }} }}
          {{ type = builtin name = eq_band_3 label = bq_peaking   control = {{ "Freq" = {:.1} "Q" = 1.0 "Gain" = {:.2} }} }}
          {{ type = builtin name = eq_band_4 label = bq_peaking   control = {{ "Freq" = {:.1} "Q" = 1.0 "Gain" = {:.2} }} }}
          {{ type = builtin name = eq_band_5 label = bq_highshelf control = {{ "Freq" = {:.1} "Q" = 0.7 "Gain" = {:.2} }} }}
        ]
        links = [
          {{ output = "eq_band_1:Out" input = "eq_band_2:In" }}
          {{ output = "eq_band_2:Out" input = "eq_band_3:In" }}
          {{ output = "eq_band_3:Out" input = "eq_band_4:In" }}
          {{ output = "eq_band_4:Out" input = "eq_band_5:In" }}
        ]
      }}
      audio.channels = 2
      audio.position = [ FL FR ]
      capture.props = {{ node.name = "podstudio_eq_in" media.class = Audio/Sink }}
      playback.props = {{ node.name = "podstudio_eq_out" node.passive = true }}
    }}
  }}
]
"#,
        freqs[0], b[0], freqs[1], b[1], freqs[2], b[2], freqs[3], b[3], freqs[4], b[4]
    );
    fs::write(&path, conf).is_ok()
}
