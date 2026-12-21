//! PodStudio desktop shell: tray popover, open-lid proximity sheet, and platform backend bridge.

#[cfg(target_os = "linux")]
mod hyprland;

use podstudio_core::{
    DaemonCommand, StateSnapshot, MODE_ADAPTIVE, MODE_ANC, MODE_OFF, MODE_TRANSPARENCY,
};
use serde_json::Value;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, State, WebviewWindow, WindowEvent};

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
        serde_json::to_value(state.service.snapshot()).unwrap_or(Value::Null)
    }
    #[cfg(windows)]
    {
        serde_json::to_value(state.service.snapshot()).unwrap_or(Value::Null)
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = state;
        serde_json::json!(null)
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

/// When the popover last hid itself because it lost focus.
static LAST_BLUR_HIDE_MS: AtomicU64 = AtomicU64::new(0);
/// Ignore transient Hyprland blur events during window show / IPC resize.
static FOCUS_GRACE_UNTIL_MS: AtomicU64 = AtomicU64::new(0);
/// Last content size measured for the main popover, re-applied when shown from `--hidden`.
static LAST_MAIN_W: AtomicU32 = AtomicU32::new(0);
static LAST_MAIN_H: AtomicU32 = AtomicU32::new(0);

fn extend_focus_grace(ms: u64) {
    let until = now_ms().saturating_add(ms);
    FOCUS_GRACE_UNTIL_MS.fetch_max(until, Ordering::Relaxed);
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Shows or hides the popover. `anchor` is the tray click position, when known.
fn toggle_main_popover(app: &AppHandle, anchor: Option<PhysicalPosition<f64>>) {
    if let Some(win) = app.get_webview_window("main") {
        if win.is_visible().unwrap_or(false) {
            let _ = win.hide();
            return;
        }
        // Clicking the tray icon first blurs (and so hides) the open popover;
        // that same click must not reopen it.
        if now_ms().saturating_sub(LAST_BLUR_HIDE_MS.load(Ordering::Relaxed)) < 250 {
            return;
        }
        if let Some(click) = anchor {
            place_near_tray(&win, click);
        }
        extend_focus_grace(450);
        let _ = win.show();
        let _ = win.set_focus();
        refit_main_if_known(&win);
    }
}

/// Anchors the popover to the tray icon, inside the monitor's work area.
/// Works on Windows and X11; Wayland compositors ignore client positioning
/// (on Hyprland, use the window rule in docs/hyprland.md).
fn place_near_tray(win: &WebviewWindow, click: PhysicalPosition<f64>) {
    let Ok(Some(monitor)) = win.monitor_from_point(click.x, click.y) else {
        return;
    };
    let Ok(size) = win.outer_size() else {
        return;
    };
    let area = monitor.work_area();
    let margin = (12.0 * monitor.scale_factor()) as i32;
    let (ax, ay) = (area.position.x, area.position.y);
    let (aw, ah) = (area.size.width as i32, area.size.height as i32);
    let (w, h) = (size.width as i32, size.height as i32);

    let x = (click.x as i32 - w / 2)
        .min(ax + aw - w - margin)
        .max(ax + margin);
    // Tray in the top half (GNOME/KDE top bar): open below it; otherwise above.
    let y = if (click.y as i32) < ay + ah / 2 {
        ay + margin
    } else {
        ay + ah - h - margin
    };
    let _ = win.set_position(PhysicalPosition::new(x, y));
}

/// Brings the popover up (never hides it): second launches and deep links.
fn show_main_popover(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        extend_focus_grace(450);
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
        refit_main_if_known(&win);
    }
}

fn refit_main_if_known(win: &WebviewWindow) {
    let w = LAST_MAIN_W.load(Ordering::Relaxed);
    let h = LAST_MAIN_H.load(Ordering::Relaxed);
    if w > 0 && h > 0 {
        fit_window_inner(win, f64::from(w), f64::from(h));
    }
}

/// Where "Buy Pro" goes. The issuer redirects to the current Stripe Payment
/// Link, so prices and links can change without an app release.
const BUY_PRO_URL: &str = "https://podstudio-license.vercel.app/buy";
const RECOVER_LICENSE_URL: &str = "https://podstudio-license.vercel.app/";

/// Sizes a window to its content (the UI measures it). See `hyprland.rs`
/// for why Hyprland needs its own path.
#[tauri::command]
fn fit_window(window: WebviewWindow, width: f64, height: f64) {
    if window.label() == "main" {
        LAST_MAIN_W.store(width.round() as u32, Ordering::Relaxed);
        LAST_MAIN_H.store(height.round() as u32, Ordering::Relaxed);
    }
    fit_window_inner(&window, width, height);
}

fn fit_window_inner(window: &WebviewWindow, width: f64, height: f64) {
    let size = tauri::LogicalSize::new(width, height);
    #[cfg(target_os = "linux")]
    if hyprland::is_running() {
        let _ = window.set_resizable(true);
        let _ = window.set_min_size(Some(tauri::LogicalSize::new(200.0, 100.0)));
        let _ = window.set_max_size(None::<tauri::LogicalSize<f64>>);
        let _ = window.set_size(size);
        if window.is_visible().unwrap_or(false) {
            extend_focus_grace(600);
            let win = window.clone();
            let title = window.title().unwrap_or_default();
            // On Wayland, tao resets `resizable` to the config default on the
            // first configure_event after map. Re-apply resizable + bounds once
            // Hyprland reports the window mapped, then fit via IPC.
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(60));
                for _ in 0..12 {
                    if hyprland::is_mapped(&title) {
                        let _ = win.set_resizable(true);
                        let _ = win.set_min_size(Some(tauri::LogicalSize::new(200.0, 100.0)));
                        let _ = win.set_max_size(None::<tauri::LogicalSize<f64>>);
                        let _ = win.set_size(size);
                        std::thread::sleep(std::time::Duration::from_millis(45));
                        if hyprland::fit(&title, width, height) {
                            return;
                        }
                    }
                    std::thread::sleep(std::time::Duration::from_millis(40));
                }
            });
        }
        return;
    }
    let _ = window.set_size(size);
}

/// The desktop's accent colour as `#rrggbb`, when it publishes one.
#[tauri::command]
async fn system_accent() -> Option<String> {
    #[cfg(target_os = "linux")]
    let rgb = podstudio_linux::appearance::accent_color().await;
    #[cfg(windows)]
    let rgb = podstudio_windows::appearance::accent_color();
    #[cfg(not(any(target_os = "linux", windows)))]
    let rgb: Option<[u8; 3]> = None;
    rgb.map(|[r, g, b]| format!("#{r:02x}{g:02x}{b:02x}"))
}

#[tauri::command]
fn open_store_page(app: AppHandle, page: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let url = match page.as_str() {
        "buy" => BUY_PRO_URL,
        "recover" => RECOVER_LICENSE_URL,
        _ => return Err(format!("unknown page {page}")),
    };
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| e.to_string())
}

/// `podstudio://activate?key=PS2-…` (from the thanks page or the license email).
fn handle_deep_link(app: &AppHandle, url: &url::Url) {
    if url.scheme() != "podstudio" || url.host_str() != Some("activate") {
        return;
    }
    let Some(key) = url
        .query_pairs()
        .find(|(name, _)| name == "key")
        .map(|(_, value)| value.into_owned())
    else {
        return;
    };
    show_main_popover(app);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        #[cfg(any(target_os = "linux", windows))]
        let result = {
            let service = app.state::<AppState>().service.clone();
            service.execute(DaemonCommand::SetLicenseKey { key }).await
        };
        #[cfg(not(any(target_os = "linux", windows)))]
        let result = {
            let _ = key;
            serde_json::json!({ "ok": false, "error": "Unsupported platform" })
        };
        let _ = app.emit("podstudio://activation", &result);
    });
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
    let builder = tauri::Builder::default();
    // Must be the first plugin: a second launch (or a podstudio:// link) is
    // handed to the running app instead of starting another one.
    #[cfg(any(target_os = "linux", windows))]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
        show_main_popover(app);
    }));
    builder
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let handle = app.handle().clone();

            #[cfg(target_os = "linux")]
            if hyprland::is_running() {
                for label in ["main", "popup"] {
                    if let Some(win) = app.get_webview_window(label) {
                        let _ = win.set_resizable(true);
                        let _ = win.set_min_size(Some(tauri::LogicalSize::new(200.0, 100.0)));
                        let _ = win.set_max_size(None::<tauri::LogicalSize<f64>>);
                    }
                }
            }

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
                                toggle_main_popover(&app_ev, None);
                            }
                        }
                    }
                });
                svc
            };

            #[cfg(target_os = "linux")]
            if hyprland::is_running() {
                for label in ["main", "popup"] {
                    if let Some(win) = app.get_webview_window(label) {
                        let _ = win.set_resizable(true);
                        let _ = win.set_min_size(Some(tauri::LogicalSize::new(200.0, 100.0)));
                        let _ = win.set_max_size(None::<tauri::LogicalSize<f64>>);
                    }
                }
            }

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
                        position,
                        ..
                    } = event
                    {
                        toggle_main_popover(tray.app_handle(), Some(position));
                    }
                })
                .on_menu_event(move |app, ev| match ev.id().as_ref() {
                    "open" => toggle_main_popover(app, None),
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

            // podstudio:// links. Installers register the scheme; AppImage and
            // dev builds register it for the current user at runtime.
            {
                use tauri_plugin_deep_link::DeepLinkExt;
                #[cfg(any(target_os = "linux", all(debug_assertions, windows)))]
                let _ = app.deep_link().register_all();
                let links = app.handle().clone();
                app.deep_link().on_open_url(move |event| {
                    for url in event.urls() {
                        handle_deep_link(&links, &url);
                    }
                });
                // Launched by a link while not running.
                if let Ok(Some(urls)) = app.deep_link().get_current() {
                    let links = app.handle().clone();
                    // Let the webview subscribe before the result is emitted.
                    tauri::async_runtime::spawn(async move {
                        tokio::time::sleep(std::time::Duration::from_millis(800)).await;
                        for url in urls {
                            handle_deep_link(&links, &url);
                        }
                    });
                }
            }

            // Start in the tray when launched by autostart (`--hidden`);
            // an explicit launch opens the popover right away.
            if !std::env::args().any(|a| a == "--hidden") {
                toggle_main_popover(app.handle(), None);
            }

            Ok(())
        })
        .on_window_event(|window, event| {
            // Behave like a popover: dismiss when focus moves elsewhere,
            // ignoring transient blur pulses triggered by show/Hyprland IPC resize.
            if window.label() == "main" {
                if let WindowEvent::Focused(false) = event {
                    if now_ms() < FOCUS_GRACE_UNTIL_MS.load(Ordering::Relaxed) {
                        return;
                    }
                    if window.is_visible().unwrap_or(false) {
                        LAST_BLUR_HIDE_MS.store(now_ms(), Ordering::Relaxed);
                        let _ = window.hide();
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            dispatch_command,
            run_mic_test,
            show_open_lid_popup,
            open_store_page,
            system_accent,
            fit_window
        ])
        .run(tauri::generate_context!())
        .expect("error while running PodStudio desktop application");
}
