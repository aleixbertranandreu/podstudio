//! `podstudio` — Sub-5ms CLI companion for Waybar, Hyprland/Sway keybinds, scripts, and headless daemon.

use podstudio_core::{
    listening_mode_name, StateSnapshot, MODE_ADAPTIVE, MODE_ANC, MODE_OFF, MODE_TRANSPARENCY,
};
use serde_json::{json, Value};
use std::env;
#[cfg(target_os = "linux")]
use std::fs;
use std::process::ExitCode;

#[cfg(target_os = "linux")]
fn send_ipc(payload: &Value) -> Option<Value> {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    let sock = podstudio_linux::config::sock_file();
    let mut stream = UnixStream::connect(&sock).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(6)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
    let line = format!("{payload}\n");
    stream.write_all(line.as_bytes()).ok()?;
    let mut reader = BufReader::new(stream);
    let mut resp = String::new();
    reader.read_line(&mut resp).ok()?;
    serde_json::from_str(resp.trim()).ok()
}

#[cfg(not(target_os = "linux"))]
fn send_ipc(_payload: &Value) -> Option<Value> {
    None
}

#[cfg(target_os = "linux")]
fn read_snapshot() -> Option<StateSnapshot> {
    let raw = fs::read_to_string(podstudio_linux::config::state_file()).ok()?;
    serde_json::from_str::<StateSnapshot>(&raw).ok()
}

#[cfg(not(target_os = "linux"))]
fn read_snapshot() -> Option<StateSnapshot> {
    None
}

fn print_waybar_status() {
    let Some(snap) = read_snapshot() else {
        println!(
            "{}",
            json!({
                "text": "󰋋",
                "tooltip": "PodStudio idle — click to launch",
                "class": "disconnected"
            })
        );
        return;
    };

    let Some(dev) = snap.device else {
        println!(
            "{}",
            json!({
                "text": "󰋋",
                "tooltip": "No paired Apple/Beats headphones",
                "class": "disconnected"
            })
        );
        return;
    };

    if dev.connected {
        let text = match snap.aap.min_bud_battery() {
            Some(pct) => format!("󰋋 {pct}%"),
            None => format!("󰋋 {}", snap.audio.codec_label()),
        };
        let mut lines = vec![format!("{} ({})", dev.display_name(), dev.model_name)];
        let mut bat_parts = Vec::new();
        if dev.capabilities.single_battery {
            if let Some(l) = snap.aap.left.level {
                bat_parts.push(format!(
                    "Battery {l}%{}",
                    if snap.aap.left.charging { "⚡" } else { "" }
                ));
            }
        } else {
            if let Some(l) = snap.aap.left.level {
                bat_parts.push(format!(
                    "L {l}%{}",
                    if snap.aap.left.charging { "⚡" } else { "" }
                ));
            }
            if let Some(r) = snap.aap.right.level {
                bat_parts.push(format!(
                    "R {r}%{}",
                    if snap.aap.right.charging { "⚡" } else { "" }
                ));
            }
            if let Some(c) = snap.aap.case.level {
                if snap.aap.case.cached {
                    bat_parts.push(format!("Case ~{c}%"));
                } else {
                    bat_parts.push(format!(
                        "Case {c}%{}",
                        if snap.aap.case.charging { "⚡" } else { "" }
                    ));
                }
            }
        }
        if !bat_parts.is_empty() {
            lines.push(bat_parts.join(" · "));
        }
        if let Some(mode) = snap.aap.listening_mode {
            lines.push(format!("Mode: {}", listening_mode_name(mode)));
        }
        let mic_lbl = if snap.audio.in_mic_profile() {
            "AirPods Mic"
        } else {
            "Laptop Mic"
        };
        lines.push(format!(
            "{} · {}% · {}",
            snap.audio.codec_label(),
            snap.audio.volume_pct,
            mic_lbl
        ));
        lines.push("L-Click: panel · M-Click: cycle ANC · R-Click: disconnect".into());

        println!(
            "{}",
            json!({
                "text": text,
                "tooltip": lines.join("\n"),
                "class": "connected"
            })
        );
    } else {
        println!(
            "{}",
            json!({
                "text": "󰋋",
                "tooltip": format!("{} (disconnected)\nL-Click: panel · R-Click: connect", dev.display_name()),
                "class": "disconnected"
            })
        );
    }
}

fn print_help() {
    println!(
        "PodStudio v2 CLI\n\n\
         Usage: podstudio <command>\n\n\
         Commands:\n  \
           status                     Waybar JSON status output\n  \
           toggle                     Toggle PodStudio desktop popover\n  \
           anc | transparency | adaptive | off | cycle\n  \
           connect | disconnect       Connect/disconnect active AirPods/Beats\n  \
           rename <name>              Write new name on-chip via AAP 0x1A\n  \
           chime [left|right|both]    Play locate chime\n  \
           license [<key> | --remove] Show, activate or remove PodStudio Pro\n  \
           daemon                     Run headless Linux D-Bus/L2CAP service"
    );
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("help");

    match cmd {
        "status" | "--status" => {
            print_waybar_status();
            ExitCode::SUCCESS
        }
        "toggle" | "--toggle" => {
            if send_ipc(&json!({ "action": "toggle_popover" })).is_some() {
                return ExitCode::SUCCESS;
            }
            // Auto-launch the desktop app if it isn't running yet
            let spawned = std::process::Command::new("podstudio-desktop")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .is_ok();
            if spawned {
                ExitCode::SUCCESS
            } else {
                eprintln!("PodStudio desktop app is not running and podstudio-desktop was not found in PATH");
                ExitCode::FAILURE
            }
        }
        "anc" => dispatch_mode(MODE_ANC),
        "transparency" | "trans" => dispatch_mode(MODE_TRANSPARENCY),
        "adaptive" => dispatch_mode(MODE_ADAPTIVE),
        "off" => dispatch_mode(MODE_OFF),
        "cycle" | "--cycle-mode" => {
            if send_ipc(&json!({ "action": "cycle_mode" }))
                .and_then(|r| r.get("ok").and_then(Value::as_bool))
                .unwrap_or(false)
            {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        "quick-connect" | "--quick-connect" => {
            let connected = read_snapshot()
                .and_then(|s| s.device)
                .map(|d| d.connected)
                .unwrap_or(false);
            let action = if connected { "disconnect" } else { "connect" };
            let ok = send_ipc(&json!({ "action": action, "mac": null }))
                .and_then(|r| r.get("ok").and_then(Value::as_bool))
                .unwrap_or(false);
            if ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        "connect" => {
            let ok = send_ipc(&json!({ "action": "connect", "mac": null }))
                .and_then(|r| r.get("ok").and_then(Value::as_bool))
                .unwrap_or(false);
            if ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        "disconnect" => {
            let ok = send_ipc(&json!({ "action": "disconnect", "mac": null }))
                .and_then(|r| r.get("ok").and_then(Value::as_bool))
                .unwrap_or(false);
            if ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        "rename" => {
            let name = args[1..].join(" ");
            if name.trim().is_empty() {
                eprintln!("Usage: podstudio rename <New Name>");
                return ExitCode::FAILURE;
            }
            let ok = send_ipc(&json!({ "action": "rename_device", "name": name }))
                .and_then(|r| r.get("ok").and_then(Value::as_bool))
                .unwrap_or(false);
            if ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        "chime" => {
            let side = args.get(1).map(String::as_str).unwrap_or("both");
            let ok = send_ipc(&json!({ "action": "play_find_my_chime", "side": side }))
                .and_then(|r| r.get("ok").and_then(Value::as_bool))
                .unwrap_or(false);
            if ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        "license" => license(args.get(1).map(String::as_str)),
        #[cfg(target_os = "linux")]
        "daemon" => {
            let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
            rt.block_on(async {
                let svc = podstudio_linux::LinuxPodStudioService::start(
                    tokio::runtime::Handle::current(),
                );
                let _ = tokio::signal::ctrl_c().await;
                svc.shutdown();
            });
            ExitCode::SUCCESS
        }
        _ => {
            print_help();
            ExitCode::SUCCESS
        }
    }
}

fn license(arg: Option<&str>) -> ExitCode {
    let request = match arg {
        None => json!({ "action": "get_state" }),
        Some("--remove") => json!({ "action": "set_license_key", "key": "" }),
        Some(key) => json!({ "action": "set_license_key", "key": key }),
    };
    let Some(reply) = send_ipc(&request) else {
        eprintln!("PodStudio is not running");
        return ExitCode::FAILURE;
    };
    if let Some(error) = reply.get("error").and_then(Value::as_str) {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    if let Some(message) = reply.get("message").and_then(Value::as_str) {
        println!("{message}");
    }
    let e = &reply["state"]["entitlements"];
    match e["tier"].as_str() {
        Some("pro") => println!(
            "PodStudio Pro · licensed to {}",
            e["licensed_to"].as_str().unwrap_or("you")
        ),
        Some("trial") => println!(
            "Pro trial · {} days left",
            e["trial_days_left"].as_u64().unwrap_or(0)
        ),
        _ if e["trial_expired"].as_bool() == Some(true) => {
            println!("Free · the Pro trial has ended")
        }
        _ => println!("Free"),
    }
    ExitCode::SUCCESS
}

fn dispatch_mode(mode: u8) -> ExitCode {
    let ok = send_ipc(&json!({ "action": "set_mode", "mode": mode }))
        .and_then(|r| r.get("ok").and_then(Value::as_bool))
        .unwrap_or(false);
    if ok {
        println!("Noise Control -> {}", listening_mode_name(mode));
        ExitCode::SUCCESS
    } else {
        eprintln!("Failed to switch mode (is PodStudio running with AirPods connected?)");
        ExitCode::FAILURE
    }
}
