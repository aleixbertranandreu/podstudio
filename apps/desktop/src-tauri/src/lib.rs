//! PodStudio's windows: the popover and the pop-up of the case.
//!
//! That's all there is here, and it runs only while they're needed: the headphones, the tray
//! icon and the shortcuts belong to `podstudio app` (`crates/podstudio-cli`), which starts this
//! program with `--window`. See `remote.rs`.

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

/// Makes the popover look like Windows' own: rounded, with a shadow, and blurring what's behind.
/// Not the pop-up, which is transparent around its card.
#[cfg(windows)]
fn dress(win: &WebviewWindow) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DwmExtendFrameIntoClientArea, DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE,
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    };
    use windows::Win32::UI::Controls::MARGINS;

    let Ok(hwnd) = win.hwnd() else { return };
    // Its 8 px are those of `--r-shell` in index.css. Windows 10 has no round corners.
    set_dwm(win, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND.0 as u32);
    set_dark(win.clone(), podstudio_windows::appearance::is_dark_theme());
    // The blur goes where the frame does: everywhere.
    let all = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
    unsafe {
        let _ = DwmExtendFrameIntoClientArea(HWND(hwnd.0), &all);
    }
    if !set_dwm(win, DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_TRANSIENTWINDOW.0 as u32) {
        // Before Windows 11 22H2.
        let _ = window_vibrancy::apply_acrylic(win, None);
    }
}

#[cfg(windows)]
fn set_dwm(
    win: &WebviewWindow,
    what: windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE,
    value: u32,
) -> bool {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    win.hwnd().is_ok_and(|hwnd| unsafe {
        DwmSetWindowAttribute(HWND(hwnd.0), what, (&value as *const u32).cast(), 4).is_ok()
    })
}

/// Whether what Windows draws behind the page is dark. It follows the theme chosen in the app,
/// which may not be the system's.
#[tauri::command]
fn set_dark(window: WebviewWindow, dark: bool) {
    #[cfg(windows)]
    if window.label() == "main" {
        use windows::Win32::Graphics::Dwm::DWMWA_USE_IMMERSIVE_DARK_MODE;
        set_dwm(&window, DWMWA_USE_IMMERSIVE_DARK_MODE, u32::from(dark));
    }
    #[cfg(not(windows))]
    let _ = (window, dark);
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
    if label == "main" {
        dress(&win);
    }
    Some(win)
}

/// Tells `podstudio app` that what it asked for is done.
fn done(app: &AppHandle) {
    app.state::<AppState>().service.shown();
}

/// Ends this program once its windows have been hidden for a while. The next time they're
/// needed, `podstudio app` starts it again.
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
                // Where they're shown too, so it can't be shown meanwhile.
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
/// Ignore transient Hyprland blur events during window show / IPC resize.
static FOCUS_GRACE_UNTIL_MS: AtomicU64 = AtomicU64::new(0);
/// Last content size measured for the main popover.
static LAST_MAIN_W: AtomicU32 = AtomicU32::new(0);
static LAST_MAIN_H: AtomicU32 = AtomicU32::new(0);
/// Where the tray icon was clicked, to stay there when its size changes. Zero when opened in
/// another way.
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
        let (x, y) = anchor.map_or((0.0, 0.0), |click| (click.x, click.y));
        LAST_ANCHOR_X.store(x.to_bits(), Ordering::Relaxed);
        LAST_ANCHOR_Y.store(y.to_bits(), Ordering::Relaxed);
        match anchor {
            Some(click) => place_near_tray(&win, click),
            None => place_default_corner(&win),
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

/// Where it goes when it wasn't opened from its icon. On Windows, next to the clock; elsewhere
/// the desktop decides.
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
/// Works on Windows and X11; Wayland compositors ignore client positioning
/// (on Hyprland, use the window rule in docs/hyprland.md).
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
    // Tray in the top half (GNOME/KDE top bar): open below it; otherwise above.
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

/// Opens the form about a model of headphones, filled in with what's known. The user reads it
/// and sends it, or not.
#[tauri::command]
fn open_device_form(app: AppHandle, device: String, report: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let mut url =
        tauri::Url::parse(&format!("{REPO_URL}/issues/new")).map_err(|e| e.to_string())?;
    // GitHub doesn't take very long ones.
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
        // The desktop's own settings first.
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

/// Shows the case pop-up at the bottom of the screen. The window is transparent and
/// comes up empty: only once it's in place is the card told to appear, so nobody sees
/// it being mapped and moved.
fn show_popup(app: &AppHandle, ble: podstudio_core::BleProximityEvent) {
    let app = app.clone();
    std::thread::spawn(move || {
        let Some(win) = window(&app, "popup") else {
            return;
        };
        wait_until_ready("popup");
        if !win.is_visible().unwrap_or(false) {
            // Where windows can place themselves (Windows, X11).
            if let (Ok(Some(m)), Ok(size)) = (win.primary_monitor(), win.outer_size()) {
                let area = m.work_area();
                let _ = win.set_position(tauri::PhysicalPosition::new(
                    area.position.x + (area.size.width as i32 - size.width as i32) / 2,
                    area.position.y + area.size.height as i32 - size.height as i32,
                ));
            }
            // No focus: it may appear while you type.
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

/// Sizes a window to its content (the UI measures it). See `podstudio_linux::hyprland`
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
    #[cfg(target_os = "linux")]
    if hyprland::is_running() && window.is_visible().unwrap_or(false) {
        /// Only the last size asked for counts.
        static ASKED: AtomicU64 = AtomicU64::new(0);
        let turn = ASKED.fetch_add(1, Ordering::Relaxed) + 1;
        extend_focus_grace(600);
        let title = window.title().unwrap_or_default();
        std::thread::spawn(move || {
            // It isn't there right after showing it, and may not take the size at first.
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
    // Windows keeps the top where it was; the bottom is what has to stay, over the taskbar.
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

/// Listens to `podstudio app`, which is what started this.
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
        // It quit, or something ended it.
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
            window_ready,
            get_state,
            dispatch_command,
            run_mic_test,
            show_open_lid_popup,
            system_accent,
            set_dark,
            fit_window,
            open_project_page,
            open_device_form,
            open_bluetooth_settings
        ])
        .build(tauri::generate_context!())
        .expect("error while running PodStudio desktop application")
        .run(|_, event| {
            // It waits to be needed again: with no windows left it stays.
            if let RunEvent::ExitRequested { code: None, api, .. } = event {
                api.prevent_exit();
            }
        });
}
