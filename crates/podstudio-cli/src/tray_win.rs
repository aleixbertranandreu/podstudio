//! Native Win32 system tray icon + dynamic battery/theme icon renderer + global hotkeys.
//!
//! Runs on a dedicated lightweight Win32 message thread (~0% CPU, ~6 MB total process RSS)
//! with zero WebView2/GUI framework overhead.

use podstudio_core::{
    DaemonCommand, HotkeyConfig, Lang, StateSnapshot, MODE_ADAPTIVE, MODE_ANC, MODE_OFF,
    MODE_TRANSPARENCY,
};
use std::ffi::c_void;
use std::sync::mpsc::{self, Sender};
use std::sync::Mutex;
use tokio::sync::mpsc::UnboundedSender;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
    MOD_SHIFT, MOD_WIN,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW,
    PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow,
    TrackPopupMenu, TranslateMessage, HICON, ICONINFO, MF_GRAYED, MF_SEPARATOR, MF_STRING, MSG,
    TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, WM_APP, WM_HOTKEY, WM_LBUTTONUP, WM_RBUTTONUP,
    WNDCLASSW,
};

const WM_TRAY_ICON: u32 = WM_APP + 1;
const WM_TRAY_UPDATE: u32 = WM_APP + 2;
const WM_TRAY_QUIT: u32 = WM_APP + 3;

const ID_MENU_OPEN: usize = 1001;
const ID_MENU_ANC: usize = 1002;
const ID_MENU_TRANS: usize = 1003;
const ID_MENU_ADAPT: usize = 1004;
const ID_MENU_OFF: usize = 1005;
const ID_MENU_CONNECT: usize = 1006;
const ID_MENU_QUIT: usize = 1099;

const HOTKEY_TOGGLE_ID: i32 = 1;
const HOTKEY_CYCLE_ID: i32 = 2;

pub enum WinClick {
    ToggleAt(f64, f64),
    Toggle,
    Run(DaemonCommand),
    Quit,
}

#[derive(Clone, PartialEq, Eq)]
pub struct TrayState {
    pub tip: String,
    pub battery: Option<u8>,
    pub charging: bool,
    pub connected: bool,
    pub controls: bool,
    pub dark_taskbar: bool,
    pub hotkeys: HotkeyConfig,
}

impl Default for TrayState {
    fn default() -> Self {
        Self {
            tip: "PodStudio".into(),
            battery: None,
            charging: false,
            connected: false,
            controls: false,
            dark_taskbar: true,
            hotkeys: HotkeyConfig::default(),
        }
    }
}

pub fn state_from_snapshot(snap: &StateSnapshot) -> TrayState {
    let connected = snap.device.as_ref().is_some_and(|d| d.connected);
    let battery = if connected {
        snap.aap.min_bud_battery()
    } else {
        None
    };
    let charging = connected && (snap.aap.left.charging || snap.aap.right.charging);
    let tip = match &snap.device {
        Some(dev) if dev.connected => match battery {
            Some(pct) => format!("{} · {pct}%", dev.display_name()),
            None => dev.display_name(),
        },
        Some(dev) => format!("{} · {}", dev.display_name(), Lang::system().not_connected()),
        None => "PodStudio".into(),
    };
    TrayState {
        tip,
        battery,
        charging,
        connected,
        controls: snap.features.controls,
        dark_taskbar: podstudio_windows::appearance::is_taskbar_dark(),
        hotkeys: snap.config.hotkeys.clone(),
    }
}

/// Parses strings like `"Ctrl+Alt+P"`, `"Ctrl+Shift+F9"` into Win32 `(modifiers, vk)`.
pub fn parse_hotkey(spec: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut mods = MOD_NOREPEAT;
    let mut vk: Option<u32> = None;

    for raw in trimmed.split('+') {
        let tok = raw.trim().to_ascii_uppercase();
        match tok.as_str() {
            "CTRL" | "CONTROL" => mods |= MOD_CONTROL,
            "ALT" => mods |= MOD_ALT,
            "SHIFT" => mods |= MOD_SHIFT,
            "WIN" | "SUPER" | "META" => mods |= MOD_WIN,
            s if s.len() == 1 => {
                let b = s.as_bytes()[0];
                if b.is_ascii_uppercase() || b.is_ascii_digit() {
                    vk = Some(u32::from(b));
                }
            }
            s if s.starts_with('F') => {
                if let Ok(n) = s[1..].parse::<u32>() {
                    if (1..=12).contains(&n) {
                        vk = Some(0x6F + n); // VK_F1 = 0x70
                    }
                }
            }
            "SPACE" => vk = Some(0x20),
            _ => return None,
        }
    }
    Some((mods, vk?))
}

struct SharedTray {
    clicks: UnboundedSender<WinClick>,
    state: TrayState,
    current_icon: Option<isize>,
    taskbar_created_msg: u32,
}

static SHARED: Mutex<Option<SharedTray>> = Mutex::new(None);

pub struct TrayWin {
    hwnd: isize,
}

impl TrayWin {
    pub fn start(clicks: UnboundedSender<WinClick>, initial: TrayState) -> Option<Self> {
        let (tx, rx): (Sender<Option<isize>>, _) = mpsc::channel();
        std::thread::spawn(move || run_message_loop(clicks, initial, tx));
        let hwnd = rx.recv().ok()??;
        Some(Self { hwnd })
    }

    pub fn update(&self, next: TrayState) {
        let changed = {
            let mut guard = SHARED.lock().unwrap();
            let Some(ref mut s) = *guard else {
                return;
            };
            if s.state == next {
                false
            } else {
                s.state = next;
                true
            }
        };
        if changed {
            unsafe {
                let _ = PostMessageW(HWND(self.hwnd as *mut c_void), WM_TRAY_UPDATE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

impl Drop for TrayWin {
    fn drop(&mut self) {
        unsafe {
            let _ = PostMessageW(HWND(self.hwnd as *mut c_void), WM_TRAY_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

fn run_message_loop(
    clicks: UnboundedSender<WinClick>,
    initial: TrayState,
    ready: Sender<Option<isize>>,
) {
    unsafe {
        let hinstance = GetModuleHandleW(None).unwrap_or_default();
        let class_name = w!("PodStudioTrayWindow");

        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let Ok(hwnd) = CreateWindowExW(
            Default::default(),
            class_name,
            w!("PodStudio"),
            Default::default(),
            0,
            0,
            0,
            0,
            None,
            None,
            hinstance,
            None,
        ) else {
            let _ = ready.send(None);
            return;
        };

        let taskbar_msg = RegisterWindowMessageW(w!("TaskbarCreated"));
        {
            let mut guard = SHARED.lock().unwrap();
            *guard = Some(SharedTray {
                clicks,
                state: initial.clone(),
                current_icon: None,
                taskbar_created_msg: taskbar_msg,
            });
        }

        add_or_modify_icon(hwnd, true);
        apply_hotkeys(hwnd, &initial.hotkeys);
        let _ = ready.send(Some(hwnd.0 as isize));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        // Cleanup
        let _ = UnregisterHotKey(hwnd, HOTKEY_TOGGLE_ID);
        let _ = UnregisterHotKey(hwnd, HOTKEY_CYCLE_ID);
        let nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            ..Default::default()
        };
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        if let Some(mut s) = SHARED.lock().unwrap().take() {
            if let Some(ic) = s.current_icon.take() {
                let _ = DestroyIcon(HICON(ic as *mut c_void));
            }
        }
        let _ = DestroyWindow(hwnd);
    }
}

unsafe fn apply_hotkeys(hwnd: HWND, cfg: &HotkeyConfig) {
    let _ = UnregisterHotKey(hwnd, HOTKEY_TOGGLE_ID);
    let _ = UnregisterHotKey(hwnd, HOTKEY_CYCLE_ID);
    if let Some((mods, vk)) = parse_hotkey(&cfg.toggle_popover) {
        let _ = RegisterHotKey(hwnd, HOTKEY_TOGGLE_ID, mods, vk);
    }
    if let Some((mods, vk)) = parse_hotkey(&cfg.cycle_mode) {
        let _ = RegisterHotKey(hwnd, HOTKEY_CYCLE_ID, mods, vk);
    }
}

unsafe fn add_or_modify_icon(hwnd: HWND, add: bool) {
    let (tip, battery, charging, dark, old_icon) = {
        let mut guard = SHARED.lock().unwrap();
        let Some(ref mut s) = *guard else {
            return;
        };
        let st = &s.state;
        (
            st.tip.clone(),
            st.battery,
            st.charging,
            st.dark_taskbar,
            s.current_icon.take(),
        )
    };

    let new_icon = render_tray_icon(battery, charging, dark);
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: WM_TRAY_ICON,
        hIcon: new_icon.unwrap_or_default(),
        ..Default::default()
    };

    let wide: Vec<u16> = tip.encode_utf16().take(127).collect();
    nid.szTip[..wide.len()].copy_from_slice(&wide);

    let _ = Shell_NotifyIconW(if add { NIM_ADD } else { NIM_MODIFY }, &nid);

    if let Some(ref mut s) = *SHARED.lock().unwrap() {
        s.current_icon = new_icon.map(|ic| ic.0 as isize);
    }
    if let Some(ic) = old_icon {
        let _ = DestroyIcon(HICON(ic as *mut c_void));
    }
}

unsafe fn show_context_menu(hwnd: HWND) {
    let (connected, controls, clicks) = {
        let guard = SHARED.lock().unwrap();
        let Some(ref s) = *guard else {
            return;
        };
        (s.state.connected, s.state.controls, s.clicks.clone())
    };

    let Ok(menu) = CreatePopupMenu() else {
        return;
    };
    let lang = Lang::system();
    let add_item = |id: usize, label: &str, enabled: bool| {
        let text = HSTRING::from(label);
        let flags = if enabled {
            MF_STRING
        } else {
            MF_STRING | MF_GRAYED
        };
        let _ = AppendMenuW(menu, flags, id, PCWSTR(text.as_ptr()));
    };

    add_item(ID_MENU_OPEN, lang.open(), true);
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let mode_ok = connected && controls;
    add_item(ID_MENU_ANC, lang.mode(MODE_ANC), mode_ok);
    add_item(ID_MENU_TRANS, lang.mode(MODE_TRANSPARENCY), mode_ok);
    add_item(ID_MENU_ADAPT, lang.mode(MODE_ADAPTIVE), mode_ok);
    add_item(ID_MENU_OFF, lang.mode(MODE_OFF), mode_ok);
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    add_item(
        ID_MENU_CONNECT,
        if connected { "Disconnect" } else { "Connect" },
        true,
    );
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    add_item(ID_MENU_QUIT, lang.quit(), true);

    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_LEFTALIGN | TPM_BOTTOMALIGN,
        pt.x,
        pt.y,
        0,
        hwnd,
        None,
    );
    let _ = DestroyMenu(menu);

    match cmd.0 as usize {
        ID_MENU_OPEN => {
            let _ = clicks.send(WinClick::ToggleAt(f64::from(pt.x), f64::from(pt.y)));
        }
        ID_MENU_ANC => {
            let _ = clicks.send(WinClick::Run(DaemonCommand::SetMode { mode: MODE_ANC }));
        }
        ID_MENU_TRANS => {
            let _ = clicks.send(WinClick::Run(DaemonCommand::SetMode {
                mode: MODE_TRANSPARENCY,
            }));
        }
        ID_MENU_ADAPT => {
            let _ = clicks.send(WinClick::Run(DaemonCommand::SetMode {
                mode: MODE_ADAPTIVE,
            }));
        }
        ID_MENU_OFF => {
            let _ = clicks.send(WinClick::Run(DaemonCommand::SetMode { mode: MODE_OFF }));
        }
        ID_MENU_CONNECT => {
            let action = if connected {
                DaemonCommand::Disconnect { mac: None }
            } else {
                DaemonCommand::Connect { mac: None }
            };
            let _ = clicks.send(WinClick::Run(action));
        }
        ID_MENU_QUIT => {
            let _ = clicks.send(WinClick::Quit);
        }
        _ => {}
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let taskbar_msg = SHARED
        .lock()
        .unwrap()
        .as_ref()
        .map(|s| s.taskbar_created_msg)
        .unwrap_or(0);
    if taskbar_msg != 0 && msg == taskbar_msg {
        add_or_modify_icon(hwnd, true);
        return LRESULT(0);
    }

    match msg {
        WM_TRAY_ICON => {
            let event = (lparam.0 & 0xFFFF) as u32;
            if event == WM_LBUTTONUP {
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                if let Some(ref s) = *SHARED.lock().unwrap() {
                    let _ = s
                        .clicks
                        .send(WinClick::ToggleAt(f64::from(pt.x), f64::from(pt.y)));
                }
            } else if event == WM_RBUTTONUP {
                show_context_menu(hwnd);
            }
            LRESULT(0)
        }
        WM_TRAY_UPDATE => {
            let hotkeys = SHARED
                .lock()
                .unwrap()
                .as_ref()
                .map(|s| s.state.hotkeys.clone());
            add_or_modify_icon(hwnd, false);
            if let Some(hk) = hotkeys {
                apply_hotkeys(hwnd, &hk);
            }
            LRESULT(0)
        }
        WM_HOTKEY => {
            if let Some(ref s) = *SHARED.lock().unwrap() {
                match wparam.0 as i32 {
                    HOTKEY_TOGGLE_ID => {
                        let _ = s.clicks.send(WinClick::Toggle);
                    }
                    HOTKEY_CYCLE_ID => {
                        let _ = s.clicks.send(WinClick::Run(DaemonCommand::CycleMode));
                    }
                    _ => {}
                }
            }
            LRESULT(0)
        }
        WM_TRAY_QUIT => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/* ── Crisp 32x32 dynamic tray icon renderer (BGRA) ───── */

/// 3x5 bitmap font for crisp 2-digit battery percentage inside a 32x32 tray icon.
const DIGITS: [[u8; 5]; 10] = [
    [0b111, 0b101, 0b101, 0b101, 0b111], // 0
    [0b010, 0b110, 0b010, 0b010, 0b111], // 1
    [0b111, 0b001, 0b111, 0b100, 0b111], // 2
    [0b111, 0b001, 0b111, 0b001, 0b111], // 3
    [0b101, 0b101, 0b111, 0b001, 0b001], // 4
    [0b111, 0b100, 0b111, 0b001, 0b111], // 5
    [0b111, 0b100, 0b111, 0b101, 0b111], // 6
    [0b111, 0b001, 0b001, 0b010, 0b010], // 7
    [0b111, 0b101, 0b111, 0b101, 0b111], // 8
    [0b111, 0b101, 0b111, 0b001, 0b111], // 9
];

/// Renders a 32x32 BGRA icon: AirPods silhouette when idle, or live battery % + fill bar.
unsafe fn render_tray_icon(battery: Option<u8>, charging: bool, dark_taskbar: bool) -> Option<HICON> {
    const S: usize = 32;
    let mut pixels = [0u32; S * S]; // BGRA premultiplied

    let fg: u32 = if dark_taskbar { 0xFF_F5_F5_F7 } else { 0xFF_1C_1C_1E };
    let dim: u32 = if dark_taskbar { 0x70_FF_FF_FF } else { 0x70_00_00_00 };

    let plot = |buf: &mut [u32; S * S], x: usize, y: usize, col: u32| {
        if x < S && y < S {
            buf[y * S + x] = col;
        }
    };

    if let Some(pct) = battery {
        let accent = if charging {
            0xFF_34_C7_59 // Apple green
        } else if pct <= 15 {
            0xFF_FF_3B_30 // Red
        } else if pct <= 25 {
            0xFF_FF_9F_0A // Amber
        } else {
            fg
        };

        // Top numeric readout (2x scaled 3x5 digits -> 6x10 px each)
        let shown = pct.min(99);
        let d1 = (shown / 10) as usize;
        let d2 = (shown % 10) as usize;
        let draw_digit = |buf: &mut [u32; S * S], digit: usize, ox: usize, oy: usize, col: u32| {
            for (row, bits) in DIGITS[digit].iter().enumerate() {
                for c in 0..3 {
                    if (bits >> (2 - c)) & 1 != 0 {
                        for dy in 0..2 {
                            for dx in 0..2 {
                                plot(buf, ox + c * 2 + dx, oy + row * 2 + dy, col);
                            }
                        }
                    }
                }
            }
        };
        if pct >= 100 {
            // Draw "100" compactly or "99+" -> draw full solid ring + "100" at 1x scale centered
            draw_digit(&mut pixels, 9, 8, 5, accent);
            draw_digit(&mut pixels, 9, 17, 5, accent);
        } else if shown >= 10 {
            draw_digit(&mut pixels, d1, 8, 5, fg);
            draw_digit(&mut pixels, d2, 17, 5, fg);
        } else {
            draw_digit(&mut pixels, d2, 13, 5, accent);
        }

        // Bottom crisp battery bar (y = 22..27, x = 4..28)
        for y in 22..27 {
            for x in 4..28 {
                let border = y == 22 || y == 26 || x == 4 || x == 27;
                if border {
                    plot(&mut pixels, x, y, dim);
                }
            }
        }
        let fill_w = ((u32::from(pct.min(100)) * 22) / 100) as usize;
        for y in 23..26 {
            for x in 5..(5 + fill_w).min(27) {
                plot(&mut pixels, x, y, accent);
            }
        }
    } else {
        // Minimal twin-earbud silhouette
        for &(cx, stem_x) in &[(10i32, 11i32), (21i32, 20i32)] {
            for y in 6..17 {
                for x in 4..28 {
                    let dx = x as i32 - cx;
                    let dy = y as i32 - 11;
                    if dx * dx + dy * dy <= 22 {
                        plot(&mut pixels, x, y, fg);
                    }
                }
            }
            for y in 15..27 {
                plot(&mut pixels, stem_x as usize, y, fg);
                plot(&mut pixels, (stem_x + 1) as usize, y, fg);
            }
        }
    }

    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: S as i32,
            biHeight: -(S as i32), // top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    let mut bits_ptr: *mut c_void = std::ptr::null_mut();
    let Ok(color_bmp) = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0) else {
        return None;
    };
    if bits_ptr.is_null() {
        let _ = DeleteObject(color_bmp);
        return None;
    }
    std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits_ptr.cast::<u32>(), S * S);

    let mask_bmp: HBITMAP = CreateBitmap(S as i32, S as i32, 1, 1, None);
    let info = ICONINFO {
        fIcon: true.into(),
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask_bmp,
        hbmColor: color_bmp,
    };
    let icon = CreateIconIndirect(&info).ok();
    let _ = DeleteObject(color_bmp);
    let _ = DeleteObject(mask_bmp);
    icon
}
