//! Windows tray daemon (`podstudio.exe app`): single-instance Win32 mutex,
//! `WindowsPodStudioService`, native Win32 tray icon + hotkeys, and ephemeral WebView2 launcher.

use crate::tray_win::{self, TrayWin, WinClick};
use crate::window_win::{AskWin, WindowWin};
use podstudio_windows::{PodStudioWinEvent, WindowsPodStudioService};
use std::process::ExitCode;
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;
use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;

struct InstanceMutex(HANDLE);

impl InstanceMutex {
    fn acquire() -> Option<Self> {
        unsafe {
            let h = CreateMutexW(None, true, w!("Local\\PodStudioAppMutex")).ok()?;
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let _ = CloseHandle(h);
                return None;
            }
            Some(Self(h))
        }
    }
}

impl Drop for InstanceMutex {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn show_running_instance() -> bool {
    (0..20).any(|_| {
        let shown = ["open_popover", "toggle_popover"].iter().any(|action| {
            crate::send_ipc(&serde_json::json!({ "action": action }))
                .is_some_and(|r| r["ok"] == true)
        });
        if !shown {
            std::thread::sleep(Duration::from_millis(150));
        }
        shown
    })
}

pub fn run(icon: bool, open: bool) -> ExitCode {
    let Some(_only) = InstanceMutex::acquire() else {
        if !open || show_running_instance() {
            return ExitCode::SUCCESS;
        }
        eprintln!("PodStudio is already running, but didn't answer");
        return ExitCode::FAILURE;
    };

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build();
    let rt = match rt {
        Ok(rt) => rt,
        Err(err) => {
            eprintln!("PodStudio couldn't start: {err}");
            return ExitCode::FAILURE;
        }
    };
    rt.block_on(serve(icon, open));
    rt.shutdown_timeout(Duration::from_millis(500));
    ExitCode::SUCCESS
}

async fn serve(icon: bool, open: bool) {
    let service = WindowsPodStudioService::start(tokio::runtime::Handle::current());
    let mut events = service.subscribe();
    let (clicks, mut clicked) = tokio::sync::mpsc::unbounded_channel();

    let initial_tray = tray_win::state_from_snapshot(&service.snapshot());
    let tray = if icon {
        TrayWin::start(clicks, initial_tray)
    } else {
        None
    };

    let mut window = WindowWin::new(service.clone());
    if open {
        window.ask(AskWin::Open);
    }

    loop {
        tokio::select! {
            event = events.recv() => match event {
                Ok(PodStudioWinEvent::StateUpdated(snap)) => {
                    window.update();
                    if let Some(ref t) = tray {
                        t.update(tray_win::state_from_snapshot(&snap));
                    }
                }
                Err(RecvError::Lagged(_)) => {
                    window.update();
                    if let Some(ref t) = tray {
                        t.update(tray_win::state_from_snapshot(&service.snapshot()));
                    }
                }
                Ok(PodStudioWinEvent::OpenLidPopup(ev)) => window.ask(AskWin::Popup(ev)),
                Ok(PodStudioWinEvent::MicTest(prog)) => window.mic_test(&prog),
                Ok(PodStudioWinEvent::TogglePopover) => window.ask(AskWin::Toggle),
                Ok(PodStudioWinEvent::OpenPopover) => window.ask(AskWin::Open),
                Ok(PodStudioWinEvent::HotkeysChanged(_)) => {
                    if let Some(ref t) = tray {
                        t.update(tray_win::state_from_snapshot(&service.snapshot()));
                    }
                }
                Err(RecvError::Closed) => break,
            },
            click = clicked.recv() => match click {
                Some(WinClick::ToggleAt(x, y)) => window.ask(AskWin::ToggleAt(x, y)),
                Some(WinClick::Toggle) => window.ask(AskWin::Toggle),
                Some(WinClick::Run(cmd)) => {
                    let s = service.clone();
                    tokio::spawn(async move {
                        let _ = s.execute(cmd).await;
                    });
                }
                Some(WinClick::Quit) | None => break,
            },
            () = window.follow() => {}
            _ = tokio::signal::ctrl_c() => break,
        }
    }
    service.shutdown();
}
