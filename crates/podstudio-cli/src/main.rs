//! `podstudio`: the app itself (`podstudio app`), and the commands for bars, shortcuts and
//! scripts, which ask it for things.

#[cfg(target_os = "linux")]
mod app;
#[cfg(target_os = "linux")]
mod tray;
#[cfg(target_os = "linux")]
mod window;

#[cfg(windows)]
mod app_win;
#[cfg(windows)]
mod tray_win;
#[cfg(windows)]
mod window_win;

use podstudio_core::{
    listening_mode_name, panel, Lang, StateSnapshot, MODE_ADAPTIVE, MODE_ANC, MODE_OFF, MODE_TRANSPARENCY,
};
use serde_json::{json, Value};
use std::env;
#[cfg(any(target_os = "linux", windows))]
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

#[cfg(windows)]
fn send_ipc(payload: &Value) -> Option<Value> {
    podstudio_windows::ipc::send_ipc(payload)
}

#[cfg(not(any(target_os = "linux", windows)))]
fn send_ipc(_payload: &Value) -> Option<Value> {
    None
}

/// Whether the app is there, even if it's busy.
#[cfg(target_os = "linux")]
fn is_running() -> bool {
    std::os::unix::net::UnixStream::connect(podstudio_linux::config::sock_file()).is_ok()
}

#[cfg(target_os = "linux")]
fn read_snapshot() -> Option<StateSnapshot> {
    let raw = fs::read_to_string(podstudio_linux::config::state_file()).ok()?;
    serde_json::from_str::<StateSnapshot>(&raw).ok()
}

#[cfg(windows)]
fn read_snapshot() -> Option<StateSnapshot> {
    let raw = fs::read_to_string(podstudio_windows::config::state_file()).ok()?;
    serde_json::from_str::<StateSnapshot>(&raw).ok()
}

#[cfg(not(any(target_os = "linux", windows)))]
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
                    let ago = snap.aap.case.seen_ts.map(|ts| ago(snap.timestamp - ts));
                    bat_parts.push(format!("Case ~{c}%{}", ago.unwrap_or_default()));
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

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn print_help() {
    println!(
        "PodStudio {VERSION}\n\n\
         Usage: podstudio <command>\n\n\
         Commands:\n  \
           status [--genmon]          What a bar shows: JSON for Waybar, or for Xfce's Generic Monitor\n  \
           watch [--waybar]           What panels show, as JSON, and every change to it\n  \
           toggle                     Toggle PodStudio desktop popover\n  \
           anc | transparency | adaptive | off | cycle\n  \
           strength <0-100>           How much noise Adaptive lets in\n  \
           switch <name> <on|off>     conversation, personalized_volume, spatial\n  \
           connect | disconnect       Connect/disconnect active AirPods/Beats\n  \
           rename <name>              Write new name on-chip via AAP 0x1A\n  \
           popup                      Show the battery pop-up\n  \
           app [--hidden]             Start PodStudio in the tray, and show its window\n  \
           daemon                     The same without the tray icon"
    );
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("help");

    match cmd {
        "status" | "--status" => {
            if args.iter().any(|a| a == "--genmon") {
                println!("{}", genmon(&panel_now().unwrap_or_else(stopped)));
            } else {
                print_waybar_status();
            }
            ExitCode::SUCCESS
        }
        "toggle" | "--toggle" => {
            if send_ipc(&json!({ "action": "toggle_popover" })).is_some() {
                return ExitCode::SUCCESS;
            }
            launch()
        }
        "watch" | "--watch" => watch(args.iter().any(|a| a == "--waybar")),
        "switch" => {
            let on = match args.get(2).map(String::as_str) {
                Some("on") => true,
                Some("off") => false,
                _ => return usage("podstudio switch <conversation|personalized_volume|spatial> <on|off>"),
            };
            match args.get(1).and_then(|id| panel::switch(id, on)) {
                Some(cmd) => run(&json!(cmd)),
                None => usage("podstudio switch <conversation|personalized_volume|spatial> <on|off>"),
            }
        }
        "strength" => match args.get(1).and_then(|v| v.parse::<u8>().ok()) {
            Some(value) => run(&json!({ "action": "set_adaptive_strength", "value": value.min(100) })),
            None => usage("podstudio strength <0-100>"),
        },
        "popup" => run(&json!({ "action": "show_popup" })),
        "anc" => dispatch_mode(MODE_ANC),
        "transparency" | "trans" => dispatch_mode(MODE_TRANSPARENCY),
        "adaptive" => dispatch_mode(MODE_ADAPTIVE),
        "off" => dispatch_mode(MODE_OFF),
        "cycle" | "--cycle-mode" => {
            run(&json!({ "action": "cycle_mode" }))
        }
        "quick-connect" | "--quick-connect" => {
            let connected = read_snapshot()
                .and_then(|s| s.device)
                .map(|d| d.connected)
                .unwrap_or(false);
            let action = if connected { "disconnect" } else { "connect" };
            run(&json!({ "action": action, "mac": null }))
        }
        "connect" => {
            run(&json!({ "action": "connect", "mac": null }))
        }
        "disconnect" => {
            run(&json!({ "action": "disconnect", "mac": null }))
        }
        "rename" => {
            let name = args[1..].join(" ");
            if name.trim().is_empty() {
                eprintln!("Usage: podstudio rename <New Name>");
                return ExitCode::FAILURE;
            }
            run(&json!({ "action": "rename_device", "name": name }))
        }
        #[cfg(target_os = "linux")]
        "app" => app::run(true, !args.iter().any(|a| a == "--hidden")),
        #[cfg(target_os = "linux")]
        "daemon" => app::run(false, false),
        #[cfg(windows)]
        "app" => app_win::run(true, !args.iter().any(|a| a == "--hidden")),
        #[cfg(windows)]
        "daemon" => app_win::run(false, false),
        // The app starts it as administrator.
        #[cfg(windows)]
        "setup" if podstudio_windows::setup::run(&args[1..]) => ExitCode::SUCCESS,
        #[cfg(windows)]
        "setup" => ExitCode::FAILURE,
        "version" | "--version" | "-V" => {
            println!("podstudio {VERSION}");
            ExitCode::SUCCESS
        }
        _ => {
            print_help();
            ExitCode::SUCCESS
        }
    }
}

/// Starts the app, on its own: it stays when whoever asked is gone.
#[cfg(target_os = "linux")]
fn launch() -> ExitCode {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    let started = env::current_exe().and_then(|me| {
        Command::new(me)
            .arg("app")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
    });
    match started {
        Ok(_) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("PodStudio couldn't start: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(windows)]
fn launch() -> ExitCode {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    let started = env::current_exe().and_then(|me| {
        Command::new(me)
            .arg("app")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS)
            .spawn()
    });
    match started {
        Ok(_) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("PodStudio couldn't start: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
fn launch() -> ExitCode {
    eprintln!("PodStudio isn't running");
    ExitCode::FAILURE
}

fn usage(text: &str) -> ExitCode {
    eprintln!("Usage: {text}");
    ExitCode::FAILURE
}

/// Prints a line whenever something changes, until whoever reads it goes away. PodStudio may
/// start and stop meanwhile.
#[cfg(target_os = "linux")]
fn watch(waybar: bool) -> ExitCode {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    let mut shown = String::new();
    let mut show = |panel: Value| {
        let line = if waybar { waybar_line(&panel) } else { panel }.to_string();
        if line == shown {
            return true;
        }
        let mut out = std::io::stdout().lock();
        let ok = writeln!(out, "{line}").and_then(|()| out.flush()).is_ok();
        shown = line;
        ok
    };
    loop {
        if let Ok(mut stream) = UnixStream::connect(podstudio_linux::config::sock_file()) {
            if stream.write_all(b"{\"action\":\"watch\"}\n").is_ok() {
                for line in BufReader::new(stream).lines() {
                    let Ok(line) = line else { break };
                    let Ok(panel) = serde_json::from_str::<Value>(&line) else { continue };
                    // One from before 3.1 answers with an error, and nothing else.
                    if panel["version"].is_u64() && !show(panel) {
                        return ExitCode::SUCCESS;
                    }
                }
            }
        }
        if !show(stopped()) {
            return ExitCode::SUCCESS;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

#[cfg(windows)]
fn watch(waybar: bool) -> ExitCode {
    use std::io::Write;
    use std::time::Duration;

    let mut shown = String::new();
    loop {
        let val = if podstudio_windows::ipc::is_running() {
            read_snapshot()
                .map(|snap| json!(podstudio_core::Panel::new(&snap, Lang::system())))
                .unwrap_or_else(stopped)
        } else {
            stopped()
        };
        let line = if waybar { waybar_line(&val) } else { val }.to_string();
        if line != shown {
            let mut out = std::io::stdout().lock();
            if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() {
                return ExitCode::SUCCESS;
            }
            shown = line;
        }
        std::thread::sleep(Duration::from_millis(750));
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
fn watch(_waybar: bool) -> ExitCode {
    eprintln!("Unsupported platform");
    ExitCode::FAILURE
}

fn stopped() -> Value {
    json!({
        "version": panel::VERSION,
        "status": "stopped",
        "name": "PodStudio",
        "detail": Lang::system().not_running(),
        "batteries": [], "modes": [], "switches": [],
        "labels": { "open": Lang::system().open() },
    })
}

/// What panels show right now, if PodStudio is running.
#[cfg(target_os = "linux")]
fn panel_now() -> Option<Value> {
    send_ipc(&json!({ "action": "watch" })).filter(|panel| panel["version"].is_u64())
}

#[cfg(windows)]
fn panel_now() -> Option<Value> {
    if !podstudio_windows::ipc::is_running() {
        return None;
    }
    read_snapshot().map(|snap| json!(podstudio_core::Panel::new(&snap, Lang::system())))
}

#[cfg(not(any(target_os = "linux", windows)))]
fn panel_now() -> Option<Value> {
    None
}

/// A panel as Xfce's Generic Monitor wants it. Its text is markup too.
fn genmon(panel: &Value) -> String {
    let bar = waybar_line(panel);
    let text = bar["text"].as_str().unwrap_or_default();
    let text = if panel["low"] == true {
        format!("<span foreground=\"#e66100\">{text}</span>")
    } else {
        text.into()
    };
    let shape = panel["shape"].as_str().unwrap_or("buds");
    let open = "podstudio toggle";
    format!(
        "<icon>podstudio-{shape}-symbolic</icon><iconclick>{open}</iconclick>\n\
         <txt>{text}</txt><txtclick>{open}</txtclick>\n<tool>{}</tool>",
        bar["tooltip"].as_str().unwrap_or_default(),
    )
}

/// A panel as Waybar wants it.
fn waybar_line(panel: &Value) -> Value {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let batteries: Vec<String> = panel["batteries"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|b| {
            let about = if b["old"] == true { "~" } else { "" };
            let charging = if b["charging"] == true { " ⚡" } else { "" };
            format!("{} {about}{}%{charging}", text(&b["label"]), b["level"])
        })
        .collect();
    let mut lines = vec![text(&panel["name"]), text(&panel["detail"])];
    lines.push(batteries.join(" · "));
    lines.retain(|l| !l.is_empty());
    let mode = panel["modes"].as_array().into_iter().flatten().find(|m| m["active"] == true);
    let mut class = vec![text(&panel["status"])];
    class.extend(mode.map(|m| text(&m["id"])));
    if panel["low"] == true {
        class.push("low".into());
    }
    let level = &panel["level"];
    json!({
        "text": level.as_u64().map(|l| format!("{l}%")).unwrap_or_default(),
        "tooltip": pango(&lines.join("\n")),
        "class": class,
        "alt": text(&panel["status"]),
        "percentage": level.as_u64().unwrap_or(0),
    })
}

/// Waybar reads tooltips as markup, and anyone can name their headphones "A & B".
fn pango(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Sends a command and prints why it failed, if it did.
fn run(cmd: &Value) -> ExitCode {
    let Some(reply) = send_ipc(cmd) else {
        eprintln!("PodStudio isn't running");
        return ExitCode::FAILURE;
    };
    if reply["ok"] == true {
        return ExitCode::SUCCESS;
    }
    eprintln!("{}", reply["error"].as_str().unwrap_or("That didn't work"));
    ExitCode::FAILURE
}

fn dispatch_mode(mode: u8) -> ExitCode {
    run(&json!({ "action": "set_mode", "mode": mode }))
}

/// How long ago an old level was read, once that's worth saying.
fn ago(secs: f64) -> String {
    let minutes = (secs / 60.0) as u64;
    match minutes {
        0 => String::new(),
        1..=59 => format!(" ({minutes} min ago)"),
        60..=1439 => format!(" ({} h ago)", minutes / 60),
        _ => format!(" ({} d ago)", minutes / 1440),
    }
}
