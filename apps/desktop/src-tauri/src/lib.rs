//! PodStudio v2 Tauri desktop shell: persistent warm Control Center popover (<16ms toggle),
//! iOS Open-Lid BLE Proximity sheet, native cross-platform System Tray, and direct Rust
//! `podstudio-linux` / `podstudio-windows` service integration.

use podstudio_core::{
    DaemonCommand, StateSnapshot, MODE_ADAPTIVE, MODE_ANC, MODE_OFF, MODE_TRANSPARENCY,
};
use serde_json::{json, Value};
use std::sync::Arc;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State};

#[cfg(target_os = "linux")]
type PlatformService = Arc<podstudio_linux::LinuxPodStudioService>;

#[cfg(windows)]
type PlatformService = Arc<podstudio_windows::WindowsPodStudioService>;

#[cfg(not(any(target_os = "linux", windows)))]
struct DummyService;
#[cfg(not(any(target_os = "linux", windows)))]
type PlatformService = Arc<DummyService>;

struct AppState {
    service: PlatformService,
}

#[tauri::command]
fn get_state(state: State<'_, AppState>) -> Value {
    #[cfg(target_os = "linux")]
    {
        serde_json::to_value(state.service.snapshot()).unwrap_or_else(|_| json!(null))
    }
    #[cfg(windows)]
    {
        serde_json::to_value(state.service.snapshot()).unwrap_or_else(|_| json!(null))
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = state;
        json!(null)
    }
}

#[tauri::command]
async fn dispatch_command(state: State<'_, AppState>, cmd: DaemonCommand) -> Result<Value, String> {
    #[cfg(target_os = "linux")]
    {
        Ok(state.service.execute(cmd).await)
    }
    #[cfg(windows)]
    {
        Ok(state.service.execute(cmd).await)
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = (state, cmd);
        Err("Unsupported platform".into())
    }
}

#[tauri::command]
async fn run_mic_test(state: State<'_, AppState>) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        state.service.run_mic_test().await
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = state;
        Ok(())
    }
}

#[tauri::command]
fn show_open_lid_popup(app: AppHandle) {
    if let Some(win) = app.get_webview_window("popup") {
        let _ = win.show();
        let _ = win.set_focus();
    }
}

fn toggle_main_popover(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        if win.is_visible().unwrap_or(false) {
            let _ = win.hide();
        } else {
            let _ = win.show();
            let _ = win.set_focus();
        }
    }
}

fn update_tray_tooltip(app: &AppHandle, snap: &StateSnapshot) {
    if let Some(tray) = app.tray_by_id("podstudio-tray") {
        let tip = if let Some(ref dev) = snap.device {
            if dev.connected {
                let bat = snap
                    .aap
                    .min_bud_battery()
                    .map(|p| format!(" · {p}%"))
                    .unwrap_or_default();
                format!("PodStudio — {}{}", dev.display_name(), bat)
            } else {
                format!("PodStudio — {} (Disconnected)", dev.display_name())
            }
        } else {
            "PodStudio — Ready".into()
        };
        let _ = tray.set_tooltip(Some(&tip));
    }
}

pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let handle = app.handle().clone();

            #[cfg(windows)]
            {
                if let Some(win) = app.get_webview_window("main") {
                    let _ = window_vibrancy::apply_acrylic(&win, Some((28, 28, 30, 210)));
                }
            }

            // Initialize platform service inside Tauri's Tokio runtime
            #[cfg(target_os = "linux")]
            let service = {
                let svc = podstudio_linux::LinuxPodStudioService::start(
                    tauri::async_runtime::handle().inner().clone(),
                );
                let mut rx = svc.subscribe();
                let app_ev = handle.clone();
                tauri::async_runtime::spawn(async move {
                    while let Ok(ev) = rx.recv().await {
                        match ev {
                            podstudio_linux::PodStudioEvent::StateUpdated(snap) => {
                                update_tray_tooltip(&app_ev, &snap);
                                let _ = app_ev.emit("podstudio://state", &snap);
                            }
                            podstudio_linux::PodStudioEvent::OpenLidPopup(ble) => {
                                let _ = app_ev.emit("podstudio://open-lid", &ble);
                                if let Some(w) = app_ev.get_webview_window("popup") {
                                    let _ = w.show();
                                    let _ = w.set_focus();
                                }
                            }
                            podstudio_linux::PodStudioEvent::MicTest(prog) => {
                                let _ = app_ev.emit("podstudio://mic-test", &prog);
                            }
                            podstudio_linux::PodStudioEvent::TogglePopover => {
                                toggle_main_popover(&app_ev);
                            }
                        }
                    }
                });
                svc
            };

            #[cfg(windows)]
            let service = {
                let svc = podstudio_windows::WindowsPodStudioService::start();
                let mut rx = svc.subscribe();
                let app_ev = handle.clone();
                tauri::async_runtime::spawn(async move {
                    while let Ok(ev) = rx.recv().await {
                        match ev {
                            podstudio_windows::PodStudioWinEvent::StateUpdated(snap) => {
                                update_tray_tooltip(&app_ev, &snap);
                                let _ = app_ev.emit("podstudio://state", &snap);
                            }
                            podstudio_windows::PodStudioWinEvent::OpenLidPopup(ble) => {
                                let _ = app_ev.emit("podstudio://open-lid", &ble);
                                if let Some(w) = app_ev.get_webview_window("popup") {
                                    let _ = w.show();
                                    let _ = w.set_focus();
                                }
                            }
                        }
                    }
                });
                svc
            };

            #[cfg(not(any(target_os = "linux", windows)))]
            let service = Arc::new(DummyService);

            app.manage(AppState {
                service: service.clone(),
            });

            // Build native System Tray (GNOME / KDE / Hyprland / Windows 10 & 11)
            let item_open = MenuItem::with_id(app, "open", "Open PodStudio", true, None::<&str>)?;
            let item_anc = MenuItem::with_id(app, "anc", "Noise Cancellation", true, None::<&str>)?;
            let item_trans = MenuItem::with_id(app, "trans", "Transparency", true, None::<&str>)?;
            let item_adapt = MenuItem::with_id(app, "adapt", "Adaptive", true, None::<&str>)?;
            let item_off = MenuItem::with_id(app, "off", "Off", true, None::<&str>)?;
            let sep = PredefinedMenuItem::separator(app)?;
            let item_quit = MenuItem::with_id(app, "quit", "Quit PodStudio", true, None::<&str>)?;

            let menu = Menu::with_items(
                app,
                &[
                    &item_open, &sep, &item_anc, &item_trans, &item_adapt, &item_off, &sep,
                    &item_quit,
                ],
            )?;

            let svc_menu = service.clone();
            let _tray = TrayIconBuilder::with_id("podstudio-tray")
                .icon(app.default_window_icon().unwrap().clone())
                .menu(&menu)
                .tooltip("PodStudio")
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        toggle_main_popover(tray.app_handle());
                    }
                })
                .on_menu_event(move |app, ev| match ev.id().as_ref() {
                    "open" => toggle_main_popover(app),
                    "quit" => app.exit(0),
                    mode_id @ ("anc" | "trans" | "adapt" | "off") => {
                        let mode = match mode_id {
                            "anc" => MODE_ANC,
                            "trans" => MODE_TRANSPARENCY,
                            "adapt" => MODE_ADAPTIVE,
                            _ => MODE_OFF,
                        };
                        #[cfg(any(target_os = "linux", windows))]
                        {
                            let s = svc_menu.clone();
                            tauri::async_runtime::spawn(async move {
                                let _ = s.execute(DaemonCommand::SetMode { mode }).await;
                            });
                        }
                        #[cfg(not(any(target_os = "linux", windows)))]
                        let _ = (mode, &svc_menu);
                    }
                    _ => {}
                })
                .build(app)?;

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            dispatch_command,
            run_mic_test,
            show_open_lid_popup
        ])
        .run(tauri::generate_context!())
        .expect("error while running PodStudio desktop application");
}
