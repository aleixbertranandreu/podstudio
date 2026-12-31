//! The app: the headphones and the tray icon. It stays running, so it's kept small, and the
//! window is another program (see `window.rs`).

use crate::tray::{self, Click, Tray};
use crate::window::{Ask, Window};
use podstudio_linux::{config, hyprland, LinuxPodStudioService, PodStudioEvent};
use std::fs::{File, OpenOptions};
use std::os::fd::AsRawFd;
use std::process::ExitCode;
use std::time::Duration;
use tokio::signal::unix::{signal, SignalKind};
use tokio::sync::broadcast::error::RecvError;

/// `icon`: whether to be in the tray. `open`: whether to start by showing the window.
pub fn run(icon: bool, open: bool) -> ExitCode {
    let Some(_only) = lock() else {
        // Already running: starting it again is asking for its window.
        if !open || show_the_running_one() {
            return ExitCode::SUCCESS;
        }
        eprintln!("PodStudio is already running, but doesn't answer");
        return ExitCode::FAILURE;
    };
    podstudio_linux::keep_memory_small();
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build();
    let rt = match rt {
        Ok(rt) => rt,
        Err(err) => {
            eprintln!("PodStudio couldn't start: {err}");
            return ExitCode::FAILURE;
        }
    };
    rt.block_on(serve(icon, open));
    // Something may be waiting for the headphones.
    rt.shutdown_timeout(Duration::from_millis(500));
    ExitCode::SUCCESS
}

/// Held while running: two at once would fight over the headphones.
fn lock() -> Option<File> {
    let _ = std::fs::create_dir_all(config::runtime_dir());
    let path = config::runtime_dir().join("app.lock");
    let file = OpenOptions::new().create(true).truncate(false).write(true).open(path).ok()?;
    // One from before 3.3 holds nothing, but it answers.
    let taken = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0;
    (!taken && !crate::is_running()).then_some(file)
}

fn show_the_running_one() -> bool {
    // It may have just started.
    (0..20).any(|_| {
        let shown = ["open_popover", "toggle_popover"].iter().any(|action| {
            crate::send_ipc(&serde_json::json!({ "action": action })).is_some_and(|r| r["ok"] == true)
        });
        if !shown {
            std::thread::sleep(Duration::from_millis(150));
        }
        shown
    })
}

async fn serve(icon: bool, open: bool) {
    if hyprland::is_running() {
        hyprland::set_rules(hyprland::WINDOW, hyprland::POPUP);
    }
    let service = LinuxPodStudioService::start(tokio::runtime::Handle::current());
    let mut events = service.subscribe();
    let (clicks, mut clicked) = tokio::sync::mpsc::unbounded_channel();
    let tray = if icon { Tray::show(clicks.clone()).await } else { None };
    let mut shown = ("PodStudio".to_string(), false);
    let mut panel_in_use = false;
    let mut window = Window::new(service.clone());
    if open {
        window.ask(Ask::Open);
    }
    let (Ok(mut term), Ok(mut int)) =
        (signal(SignalKind::terminate()), signal(SignalKind::interrupt()))
    else {
        return;
    };
    // What starting needed and won't be used again.
    let mut settled = Box::pin(tokio::time::sleep(Duration::from_secs(10)));

    loop {
        tokio::select! {
            event = events.recv() => match event {
                Ok(PodStudioEvent::StateUpdated(snap)) => {
                    window.update();
                    tray::update(&tray, &mut shown, tray::tip(&snap), panel_in_use).await;
                }
                // Fell behind and lost some: show how things are now.
                Err(RecvError::Lagged(_)) => {
                    window.update();
                    let tip = tray::tip(&service.snapshot());
                    tray::update(&tray, &mut shown, tip, panel_in_use).await;
                }
                Ok(PodStudioEvent::OpenLidPopup(ev)) => window.ask(Ask::Popup(ev)),
                Ok(PodStudioEvent::MicTest(progress)) => window.mic_test(&progress),
                Ok(PodStudioEvent::TogglePopover) => window.ask(Ask::Toggle),
                Ok(PodStudioEvent::OpenPopover) => window.ask(Ask::Open),
                Ok(PodStudioEvent::PanelInUse(in_use)) => {
                    panel_in_use = in_use;
                    let tip = shown.0.clone();
                    tray::update(&tray, &mut shown, tip, in_use).await;
                }
                Err(RecvError::Closed) => break,
            },
            click = clicked.recv() => match click {
                Some(Click::Toggle) => window.ask(Ask::Toggle),
                Some(Click::Run(cmd)) => {
                    let service = service.clone();
                    tokio::spawn(async move { service.execute(cmd).await });
                }
                Some(Click::Quit) | None => break,
            },
            () = window.follow() => {}
            () = &mut settled => {
                podstudio_linux::release_memory();
                settled.as_mut().reset(tokio::time::Instant::now() + Duration::from_secs(600));
            }
            _ = term.recv() => break,
            _ = int.recv() => break,
        }
    }
    service.shutdown();
}
