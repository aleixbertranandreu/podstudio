//! PodStudio's windows: the popover and the open-lid proximity pop-up.
//!
//! On both Linux and Windows this binary is ONLY the lightweight ephemeral UI window:
//! the headphones, Bluetooth/audio service, tray icon, CLI IPC, and global hotkeys all
//! live in `podstudio app` (`crates/podstudio-cli`), which starts this process on demand
//! with `--window` and lets it exit after hiding to keep idle tray RAM under ~10 MB.

mod remote;

use podstudio_core::DaemonCommand;
#[cfg(target_os = "linux")]
use podstudio_linux::hyprland;
use serde_json::Value;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, RunEvent, State, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};

type PlatformService = Arc<remote::Remote>;

struct AppState {
    service: PlatformService,
}

#[tauri::command]
async fn get_state(state: State<'_, AppState>) -> Result<Value, ()> {
    Ok(state.service.state().await)
}

#[tauri::command]
async fn dispatch_command(state: State<'_, AppState>, cmd: DaemonCommand) -> Result<Value, String> {
    Ok(state.service.run(cmd).await)
}

#[tauri::command]
async fn run_mic_test(state: State<'_, AppState>) -> Result<(), String> {
    state.service.test_mic().await
}

#[tauri::command]
fn show_open_lid_popup(app: AppHandle, event: podstudio_core::BleProximityEvent) {
    show_popup(&app, event);
}

/// Windows whose page can take events: a bit for each. See `bit`.
static READY: AtomicU32 = AtomicU32::new(0);

fn bit(label: &str) -> u32 {
    if label == "main" {
        1
    } else {
        2
    }
}

fn is_ready(label: &str) -> bool {
    READY.load(Ordering::Relaxed) & bit(label) != 0
}

/// The page has its data and listens to events.
#[tauri::command]
fn window_ready(window: WebviewWindow) {
    READY.fetch_or(bit(window.label()), Ordering::Relaxed);
}

/// Waits for the page of a window that was just made. Not in the main thread, which loads it.
fn wait_until_ready(label: &str) {
    for _ in 0..300 {
        if is_ready(label) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// Applies Windows 11 native DWM rounded corners, transient acrylic backdrop, and drop shadow,
/// with clean fallback to Windows 10 acrylic vibrancy.
#[cfg(windows)]
fn apply_windows_chrome(win: &WebviewWindow, label: &str) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_SYSTEMBACKDROP_TYPE,
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    };
    use windows::Win32::UI::Controls::MARGINS;

    let Ok(raw_hwnd) = win.hwnd() else {
        return;
    };
    let hwnd = HWND(raw_hwnd.0);

    unsafe {
        // Native Windows 11 rounded corners + shadow
        let corner = DWMWCP_ROUND.0 as u32;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&corner as *const u32).cast(),
            std::mem::size_of::<u32>() as u32,
        );

        // Match system light/dark mode for DWM border & backdrop tint
        let dark: u32 = u32::from(podstudio_windows::appearance::is_dark_theme());
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&dark as *const u32).cast(),
            std::mem::size_of::<u32>() as u32,
        );

        if label == "main" {
            // Extend glass frame to enable native shadow + system backdrop
            let margins = MARGINS {
                cxLeftWidth: -1,
                cxRightWidth: -1,
                cyTopHeight: -1,
                cyBottomHeight: -1,
            };
            let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);

            // DWMSBT_TRANSIENTWINDOW (3) = Windows 11 Acrylic Flyout; fallback to Win10 acrylic
            let backdrop: u32 = 3;
            let res = DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                (&backdrop as *const u32).cast(),
                std::mem::size_of::<u32>() as u32,
            );
            if res.is_err() {
                let _ = window_vibrancy::apply_acrylic(win, None);
            }
        }
    }
}

/// One of the windows in tauri.conf.json, made now if it isn't there.
fn window(app: &AppHandle, label: &str) -> Option<WebviewWindow> {
    if let Some(win) = app.get_webview_window(label) {
        return Some(win);
    }
    let config = app.config().app.windows.iter().find(|w| w.label == label)?;
    READY.fetch_and(!bit(label), Ordering::Relaxed);
    let builder = WebviewWindowBuilder::from_config(app, config);
    // Hyprland resizes the popover, but not beyond what the window allows, and one that isn't
    // resizable allows a single size. Set later, it's lost when the window is first shown.
    #[cfg(target_os = "linux")]
    let builder = builder.map(|b| match label {
        "main" if hyprland::is_running() => b.resizable(true).min_inner_size(200.0, 100.0),
        _ => b,
    });
    let built = builder.and_then(|b| b.build());
    let win = match built {
        Ok(win) => win,
        // Someone else made it at the same time.
        Err(err) => {
            return app.get_webview_window(label).or_else(|| {
                eprintln!("[window] {label}: {err}");
                None
            });
        }
    };
    #[cfg(windows)]
    apply_windows_chrome(&win, label);
    Some(win)
}

/// Tells `podstudio app` that what it asked for is done.
fn done(app: &AppHandle) {
    app.state::<AppState>().service.shown();
}

/// Ends this window process once all its windows have been hidden for 30 seconds.
/// The next time a window is needed, `podstudio app` launches it again cleanly.
fn spawn_reaper(app: AppHandle) {
    const EVERY: std::time::Duration = std::time::Duration::from_secs(5);
    const ROUNDS: u32 = 6;
    fn is_hidden(app: &AppHandle) -> bool {
        !app.webview_windows()
            .values()
            .any(|win| win.is_visible().unwrap_or(true))
    }
    tauri::async_runtime::spawn(async move {
        let mut rounds = 0;
        loop {
            tokio::time::sleep(EVERY).await;
            rounds = if is_hidden(&app) { rounds + 1 } else { 0 };
            if rounds >= ROUNDS {
                let app_main = app.clone();
                let _ = app.run_on_main_thread(move || {
                    if is_hidden(&app_main) {
                        app_main.exit(0);
                    }
                });
            }
        }
    });
}

/// When the popover last hid itself because it lost focus.
static LAST_BLUR_HIDE_MS: AtomicU64 = AtomicU64::new(0);
/// Ignore transient blur events during window show / resize.
static FOCUS_GRACE_UNTIL_MS: AtomicU64 = AtomicU64::new(0);
/// Last content size measured for the main popover.
static LAST_MAIN_W: AtomicU32 = AtomicU32::new(0);
static LAST_MAIN_H: AtomicU32 = AtomicU32::new(0);
/// Last tray anchor point so resizing keeps the popover bottom-aligned above the taskbar.
static LAST_ANCHOR_X: AtomicU64 = AtomicU64::new(0);
static LAST_ANCHOR_Y: AtomicU64 = AtomicU64::new(0);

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
            return done(app);
        }
        // Clicking the tray icon first blurs (and so hides) the open popover;
        // that same click must not reopen it.
        if now_ms().saturating_sub(LAST_BLUR_HIDE_MS.load(Ordering::Relaxed)) < 250 {
            return done(app);
        }
    }
    open_main_popover(app, anchor);
}

/// Shows the popover, making it first if it isn't there. It never shows up empty.
fn open_main_popover(app: &AppHandle, anchor: Option<PhysicalPosition<f64>>) {
    let Some(win) = window(app, "main") else {
        return;
    };
    let app_done = app.clone();
    let present = move || {
        refit_main_if_known(&win);
        if let Some(click) = anchor {
            LAST_ANCHOR_X.store(click.x.to_bits(), Ordering::Relaxed);
            LAST_ANCHOR_Y.store(click.y.to_bits(), Ordering::Relaxed);
            place_near_tray(&win, click);
        } else {
            place_default_corner(&win);
        }
        extend_focus_grace(450);
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
        done(&app_done);
    };
    if is_ready("main") {
        return present();
    }
    let app = app.clone();
    std::thread::spawn(move || {
        wait_until_ready("main");
        let _ = app.run_on_main_thread(present);
    });
}

/// Fallback placement when opened without a tray click (e.g. shortcut / second launch):
/// bottom-right of primary monitor work area on Windows.
fn place_default_corner(win: &WebviewWindow) {
    #[cfg(windows)]
    {
        let Ok(Some(monitor)) = win.primary_monitor() else {
            return;
        };
        let Ok(size) = win.outer_size() else {
            return;
        };
        let area = monitor.work_area();
        let margin = (12.0 * monitor.scale_factor()) as i32;
        let x = area.position.x + area.size.width as i32 - size.width as i32 - margin;
        let y = area.position.y + area.size.height as i32 - size.height as i32 - margin;
        let _ = win.set_position(PhysicalPosition::new(x, y));
    }
    #[cfg(not(windows))]
    let _ = win;
}

/// Anchors the popover to the tray icon, inside the monitor's work area.
fn place_near_tray(win: &WebviewWindow, click: PhysicalPosition<f64>) {
    let Ok(Some(monitor)) = win.monitor_from_point(click.x, click.y) else {
        place_default_corner(win);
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
    let y = if (click.y as i32) < ay + ah / 2 {
        ay + margin
    } else {
        ay + ah - h - margin
    };
    let _ = win.set_position(PhysicalPosition::new(x, y));
}

fn refit_main_if_known(win: &WebviewWindow) {
    let w = LAST_MAIN_W.load(Ordering::Relaxed);
    let h = LAST_MAIN_H.load(Ordering::Relaxed);
    if w > 0 && h > 0 {
        fit_window_inner(win, f64::from(w), f64::from(h));
    }
}

const REPO_URL: &str = "https://github.com/aleixbertranandreu/podstudio";

/// Opens the project page, its issue form ("issues") or the last version ("latest").
#[tauri::command]
fn open_project_page(app: AppHandle, page: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let url = match page.as_str() {
        "issues" => format!("{REPO_URL}/issues/new/choose"),
        "latest" => format!("{REPO_URL}/releases/latest"),
        _ => REPO_URL.to_string(),
    };
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| e.to_string())
}

/// Opens the form about a model of headphones, filled in with what's known.
#[tauri::command]
fn open_device_form(app: AppHandle, device: String, report: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let mut url =
        tauri::Url::parse(&format!("{REPO_URL}/issues/new")).map_err(|e| e.to_string())?;
    let short = |text: &str| text.chars().take(1500).collect::<String>();
    url.query_pairs_mut()
        .append_pair("template", "device.yml")
        .append_pair("title", &short(&device))
        .append_pair("device", &short(&device))
        .append_pair("report", &short(&report));
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| e.to_string())
}

/// Opens the system's Bluetooth settings. False when none was found.
#[tauri::command]
fn open_bluetooth_settings(app: AppHandle) -> bool {
    #[cfg(windows)]
    {
        use tauri_plugin_opener::OpenerExt;
        app.opener()
            .open_url("ms-settings:bluetooth", None::<&str>)
            .is_ok()
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        let mut tools: Vec<&[&str]> = vec![
            &["blueman-manager"],
            &["overskride"],
            &["blueberry"],
            &["systemsettings", "kcm_bluetooth"],
            &["gnome-control-center", "bluetooth"],
        ];
        if desktop.contains("GNOME") {
            tools.rotate_right(1);
        } else if desktop.contains("KDE") {
            tools.rotate_left(3);
        }
        tools.iter().any(|cmd| {
            std::process::Command::new(cmd[0])
                .args(&cmd[1..])
                .spawn()
                .map(|mut child| {
                    std::thread::spawn(move || child.wait());
                })
                .is_ok()
        })
    }
}

/// Shows the case pop-up at the bottom of the screen.
fn show_popup(app: &AppHandle, ble: podstudio_core::BleProximityEvent) {
    let app = app.clone();
    std::thread::spawn(move || {
        let Some(win) = window(&app, "popup") else {
            return;
        };
        wait_until_ready("popup");
        if !win.is_visible().unwrap_or(false) {
            if let (Ok(Some(m)), Ok(size)) = (win.primary_monitor(), win.outer_size()) {
                let area = m.work_area();
                let _ = win.set_position(tauri::PhysicalPosition::new(
                    area.position.x + (area.size.width as i32 - size.width as i32) / 2,
                    area.position.y + area.size.height as i32 - size.height as i32,
                ));
            }
            let _ = win.show();
            #[cfg(target_os = "linux")]
            if hyprland::is_running() {
                for _ in 0..25 {
                    if hyprland::place_at_bottom(hyprland::POPUP) {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(12));
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        let _ = app.emit("podstudio://open-lid", &ble);
        done(&app);
    });
}

/// Sizes a window to its content (the UI measures it).
#[tauri::command]
fn fit_window(window: WebviewWindow, width: f64, height: f64) {
    if window.label() == "main" {
        LAST_MAIN_W.store(width.round() as u32, Ordering::Relaxed);
        LAST_MAIN_H.store(height.round() as u32, Ordering::Relaxed);
    }
    fit_window_inner(&window, width, height);
}

fn fit_window_inner(window: &WebviewWindow, width: f64, height: f64) {
    #[cfg(target_os = "linux")]
    if hyprland::is_running() && window.is_visible().unwrap_or(false) {
        static ASKED: AtomicU64 = AtomicU64::new(0);
        let turn = ASKED.fetch_add(1, Ordering::Relaxed) + 1;
        extend_focus_grace(600);
        let title = window.title().unwrap_or_default();
        std::thread::spawn(move || {
            for _ in 0..25 {
                if ASKED.load(Ordering::Relaxed) != turn || hyprland::fit(&title, width, height) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
        });
        return;
    }
    let _ = window.set_size(tauri::LogicalSize::new(width, height));
    // On Windows, keep the flyout anchored cleanly above the taskbar when its height changes.
    #[cfg(windows)]
    if window.label() == "main" && window.is_visible().unwrap_or(false) {
        let ax = f64::from_bits(LAST_ANCHOR_X.load(Ordering::Relaxed));
        let ay = f64::from_bits(LAST_ANCHOR_Y.load(Ordering::Relaxed));
        if ax > 0.0 || ay > 0.0 {
            place_near_tray(window, PhysicalPosition::new(ax, ay));
        } else {
            place_default_corner(window);
        }
    }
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

/// Listens to `podstudio app`, which is what started this window process.
fn connect(app: &AppHandle) -> PlatformService {
    use remote::Asked;
    let (asked, gone) = (app.clone(), app.clone());
    let service = remote::Remote::listen(
        move |what| match what {
            Asked::State(state) => {
                let _ = asked.emit("podstudio://state", &state);
            }
            Asked::MicTest(progress) => {
                let _ = asked.emit("podstudio://mic-test", &progress);
            }
            Asked::Popup(ble) => show_popup(&asked, ble),
            Asked::Open => {
                let h = asked.clone();
                let _ = asked.run_on_main_thread(move || open_main_popover(&h, None));
            }
            Asked::Toggle => {
                let h = asked.clone();
                let _ = asked.run_on_main_thread(move || toggle_main_popover(&h, None));
            }
            Asked::ToggleAt(x, y) => {
                let h = asked.clone();
                let _ = asked.run_on_main_thread(move || {
                    toggle_main_popover(&h, Some(PhysicalPosition::new(x, y)));
                });
            }
        },
        move || gone.exit(0),
    );
    spawn_reaper(app.clone());
    service
}

pub fn run() {
    if !std::env::args().any(|a| a == "--window") {
        remote::hand_over();
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let service = connect(app.handle());
            app.manage(AppState { service });
            Ok(())
        })
        .on_window_event(|window, event| {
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
            window_ready,
            get_state,
            dispatch_command,
            run_mic_test,
            show_open_lid_popup,
            system_accent,
            fit_window,
            open_project_page,
            open_device_form,
            open_bluetooth_settings
        ])
        .build(tauri::generate_context!())
        .expect("error while running PodStudio desktop application")
        .run(|_, event| {
            if let RunEvent::ExitRequested { code: None, api, .. } = event {
                api.prevent_exit();
            }
        });
}
