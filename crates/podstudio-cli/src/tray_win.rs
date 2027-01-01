//! The tray icon on Windows, its menu, and the shortcuts that work in any app.
//!
//! It talks to Windows itself, in a thread of its own, so nothing graphical is loaded for it.

use crate::window_win::lock;
use podstudio_core::{
    DaemonCommand, HotkeyConfig, Lang, StateSnapshot, MODE_ADAPTIVE, MODE_ANC, MODE_OFF,
    MODE_TRANSPARENCY,
};
use std::ffi::c_void;
use std::sync::mpsc::{self, Sender};
use std::sync::Mutex;
use tokio::sync::mpsc::UnboundedSender;
use windows::core::{w, HSTRING, PCSTR, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::{
    GetModuleHandleW, GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
    MOD_SHIFT, MOD_WIN,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW,
    GetSystemMetrics, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW,
    SetForegroundWindow, TrackPopupMenu, TranslateMessage, HICON, LR_DEFAULTCOLOR, MF_CHECKED,
    MF_SEPARATOR, MF_STRING, MSG, SM_CXSMICON, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD,
    WM_APP, WM_HOTKEY, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSW,
};

const WM_TRAY_ICON: u32 = WM_APP + 1;
const WM_TRAY_UPDATE: u32 = WM_APP + 2;
const WM_TRAY_QUIT: u32 = WM_APP + 3;

const OPEN: usize = 1;
const CONNECT: usize = 2;
const QUIT: usize = 3;
/// Plus the mode.
const MODES: usize = 10;

const TOGGLE_KEY: i32 = 1;
const CYCLE_KEY: i32 = 2;

/// What the user does with the icon or the shortcuts.
pub enum WinClick {
    /// Clicked here.
    ToggleAt(f64, f64),
    Toggle,
    Run(DaemonCommand),
    /// Another app has this shortcut already.
    Taken(String),
    Quit,
}

#[derive(Clone, PartialEq, Eq, Default)]
pub struct TrayState {
    tip: String,
    /// Whether they're connected, if there are any.
    connected: Option<bool>,
    /// The mode they're in, if it can be changed.
    mode: Option<u8>,
    controls: bool,
    hotkeys: HotkeyConfig,
}

pub fn state_from_snapshot(snap: &StateSnapshot) -> TrayState {
    let connected = snap.device.as_ref().map(|d| d.connected);
    let tip = match &snap.device {
        Some(dev) if !dev.connected => {
            format!("{} · {}", dev.display_name(), Lang::system().not_connected())
        }
        Some(dev) => match snap.aap.min_bud_battery() {
            Some(pct) => format!("{} · {pct}%", dev.display_name()),
            None => dev.display_name(),
        },
        None => "PodStudio".into(),
    };
    TrayState {
        tip,
        connected,
        mode: snap.aap.listening_mode,
        controls: connected == Some(true) && snap.features.controls && snap.aap.aap_connected,
        hotkeys: snap.config.hotkeys.clone(),
    }
}

/// A shortcut such as `Ctrl+Alt+P`, as Windows takes it. Letters on their own, or only with
/// Shift, are for writing.
pub fn parse_hotkey(spec: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let (mut mods, mut key) = (HOT_KEY_MODIFIERS(0), None);
    for part in spec.split('+') {
        let part = part.trim().to_ascii_uppercase();
        let more = match part.as_str() {
            "CTRL" => MOD_CONTROL,
            "ALT" => MOD_ALT,
            "SHIFT" => MOD_SHIFT,
            "WIN" => MOD_WIN,
            _ => {
                let code = match part.as_bytes() {
                    b"SPACE" => 0x20,
                    [c] if c.is_ascii_alphanumeric() => u32::from(*c),
                    [b'F', ..] => {
                        0x6F + part[1..].parse::<u32>().ok().filter(|n| (1..=12).contains(n))?
                    }
                    _ => return None,
                };
                if key.replace(code).is_some() {
                    return None;
                }
                continue;
            }
        };
        mods |= more;
    }
    let key = key?;
    let is_function = (0x70..0x7C).contains(&key);
    let enough = is_function || (mods & (MOD_CONTROL | MOD_ALT | MOD_WIN)).0 != 0;
    enough.then_some((mods | MOD_NOREPEAT, key))
}

struct Shared {
    clicks: UnboundedSender<WinClick>,
    state: TrayState,
    /// The shortcuts registered now.
    keys: HotkeyConfig,
    icon: isize,
    /// What Windows sends when the taskbar starts again, and has forgotten the icons.
    taskbar_created: u32,
}

static SHARED: Mutex<Option<Shared>> = Mutex::new(None);

fn click(what: WinClick) {
    if let Some(shared) = &*lock(&SHARED) {
        let _ = shared.clicks.send(what);
    }
}

pub struct TrayWin {
    hwnd: isize,
}

impl TrayWin {
    pub fn start(clicks: UnboundedSender<WinClick>, initial: TrayState) -> Option<Self> {
        let (ready, started) = mpsc::channel();
        std::thread::spawn(move || unsafe { run(clicks, initial, ready) });
        Some(Self { hwnd: started.recv().ok()? })
    }

    /// Cheap when nothing changed.
    pub fn update(&self, next: TrayState) {
        if let Some(shared) = &mut *lock(&SHARED) {
            if std::mem::replace(&mut shared.state, next.clone()) == next {
                return;
            }
        }
        self.post(WM_TRAY_UPDATE);
    }

    fn post(&self, message: u32) {
        let hwnd = HWND(self.hwnd as *mut c_void);
        unsafe {
            let _ = PostMessageW(hwnd, message, WPARAM(0), LPARAM(0));
        }
    }
}

impl Drop for TrayWin {
    fn drop(&mut self) {
        self.post(WM_TRAY_QUIT);
    }
}

unsafe fn run(clicks: UnboundedSender<WinClick>, state: TrayState, ready: Sender<isize>) {
    use_dark_menus();
    let instance = GetModuleHandleW(None).unwrap_or_default();
    let class = w!("PodStudioTrayWindow");
    RegisterClassW(&WNDCLASSW {
        lpfnWndProc: Some(on_message),
        hInstance: instance.into(),
        lpszClassName: class,
        ..Default::default()
    });
    // Never shown: it's what gets the messages.
    let style = Default::default();
    let made = CreateWindowExW(
        Default::default(), class, w!("PodStudio"), style, 0, 0, 0, 0, None, None, instance, None,
    );
    let Ok(hwnd) = made else { return };
    *lock(&SHARED) = Some(Shared {
        clicks,
        state,
        keys: HotkeyConfig::default(),
        icon: load_icon().0 as isize,
        taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
    });
    show_icon(hwnd, true);
    apply_hotkeys(hwnd);
    let _ = ready.send(hwnd.0 as isize);

    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }

    let _ = Shell_NotifyIconW(NIM_DELETE, &icon_data(hwnd));
    if let Some(shared) = lock(&SHARED).take() {
        let _ = DestroyIcon(HICON(shared.icon as *mut c_void));
    }
    let _ = DestroyWindow(hwnd);
}

/// Menus follow the system's theme, like those of Windows' own apps. Windows has no documented
/// way to ask for it; this one is what everybody uses, and nothing happens without it.
unsafe fn use_dark_menus() {
    const SET_PREFERRED_APP_MODE: usize = 135;
    const ALLOW_DARK: i32 = 1;
    let Ok(theme) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else {
        return;
    };
    if let Some(set) = GetProcAddress(theme, PCSTR(SET_PREFERRED_APP_MODE as *const u8)) {
        let set: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set);
        set(ALLOW_DARK);
    }
}

/// The app's icon, at the size of this taskbar.
unsafe fn load_icon() -> HICON {
    const ICON: &[u8] = include_bytes!("../../../apps/desktop/src-tauri/icons/icon.ico");
    let wanted = GetSystemMetrics(SM_CXSMICON).max(16);
    image(ICON, wanted as u32)
        .and_then(|png| {
            CreateIconFromResourceEx(png, true, 0x0003_0000, wanted, wanted, LR_DEFAULTCOLOR).ok()
        })
        .unwrap_or_default()
}

/// The smallest image in an .ico file that's at least this big.
fn image(ico: &[u8], wanted: u32) -> Option<&[u8]> {
    let word = |at: usize| Some(u32::from_le_bytes(ico.get(at..at + 4)?.try_into().ok()?) as usize);
    let count = usize::from(*ico.get(4)?);
    let sizes = (0..count).filter_map(|i| {
        let entry = 6 + 16 * i;
        // 256 doesn't fit in its byte.
        let size = match *ico.get(entry)? {
            0 => 256,
            n => u32::from(n),
        };
        Some((size, ico.get(word(entry + 12)?..)?.get(..word(entry + 8)?)?))
    });
    sizes.filter(|(size, _)| *size >= wanted).min_by_key(|(size, _)| *size).map(|(_, png)| png)
}

fn icon_data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    }
}

unsafe fn show_icon(hwnd: HWND, new: bool) {
    let (tip, icon) = match &*lock(&SHARED) {
        Some(shared) => (shared.state.tip.clone(), shared.icon),
        None => return,
    };
    let mut data = NOTIFYICONDATAW {
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: WM_TRAY_ICON,
        hIcon: HICON(icon as *mut c_void),
        ..icon_data(hwnd)
    };
    let room = data.szTip.len() - 1;
    for (to, c) in data.szTip[..room].iter_mut().zip(tip.encode_utf16()) {
        *to = c;
    }
    let _ = Shell_NotifyIconW(if new { NIM_ADD } else { NIM_MODIFY }, &data);
}

/// Registers the shortcuts, if they aren't the ones there are.
unsafe fn apply_hotkeys(hwnd: HWND) {
    let (keys, before) = match &mut *lock(&SHARED) {
        Some(shared) => {
            let keys = shared.state.hotkeys.clone();
            (keys.clone(), std::mem::replace(&mut shared.keys, keys))
        }
        None => return,
    };
    for (id, spec, before) in [
        (TOGGLE_KEY, keys.toggle_popover, before.toggle_popover),
        (CYCLE_KEY, keys.cycle_mode, before.cycle_mode),
    ] {
        if spec == before {
            continue;
        }
        let _ = UnregisterHotKey(hwnd, id);
        if let Some((mods, key)) = parse_hotkey(&spec) {
            if RegisterHotKey(hwnd, id, mods, key).is_err() {
                click(WinClick::Taken(spec));
            }
        }
    }
}

unsafe fn show_menu(hwnd: HWND) {
    let state = match &*lock(&SHARED) {
        Some(shared) => shared.state.clone(),
        None => return,
    };
    let Ok(menu) = CreatePopupMenu() else { return };
    let lang = Lang::system();
    let add = |id: usize, label: &str, checked: bool| {
        // An & would underline the next letter.
        let text = HSTRING::from(label.replace('&', "&&"));
        let flags = if checked { MF_STRING | MF_CHECKED } else { MF_STRING };
        let _ = AppendMenuW(menu, flags, id, PCWSTR(text.as_ptr()));
    };
    let line = || {
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    };
    add(OPEN, lang.open(), false);
    line();
    if state.controls {
        for mode in [MODE_ANC, MODE_TRANSPARENCY, MODE_ADAPTIVE, MODE_OFF] {
            add(MODES + usize::from(mode), lang.mode(mode), state.mode == Some(mode));
        }
        line();
    }
    if let Some(connected) = state.connected {
        add(CONNECT, if connected { lang.disconnect() } else { lang.connect() }, false);
        line();
    }
    add(QUIT, lang.quit(), false);

    let mut at = POINT::default();
    let _ = GetCursorPos(&mut at);
    // Without these two, the menu stays there after clicking somewhere else.
    let _ = SetForegroundWindow(hwnd);
    let flags = TPM_RETURNCMD | TPM_LEFTALIGN | TPM_BOTTOMALIGN;
    let chosen = TrackPopupMenu(menu, flags, at.x, at.y, 0, hwnd, None);
    let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
    let _ = DestroyMenu(menu);

    match chosen.0 as usize {
        0 => {}
        OPEN => click(WinClick::ToggleAt(f64::from(at.x), f64::from(at.y))),
        CONNECT if state.connected == Some(true) => {
            click(WinClick::Run(DaemonCommand::Disconnect { mac: None }));
        }
        CONNECT => click(WinClick::Run(DaemonCommand::Connect { mac: None })),
        QUIT => click(WinClick::Quit),
        mode => click(WinClick::Run(DaemonCommand::SetMode { mode: (mode - MODES) as u8 })),
    }
}

unsafe extern "system" fn on_message(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_TRAY_ICON => match (lparam.0 & 0xFFFF) as u32 {
            WM_LBUTTONUP => {
                let mut at = POINT::default();
                let _ = GetCursorPos(&mut at);
                click(WinClick::ToggleAt(f64::from(at.x), f64::from(at.y)));
            }
            WM_RBUTTONUP => show_menu(hwnd),
            _ => {}
        },
        WM_TRAY_UPDATE => {
            show_icon(hwnd, false);
            apply_hotkeys(hwnd);
        }
        WM_HOTKEY if wparam.0 as i32 == TOGGLE_KEY => click(WinClick::Toggle),
        WM_HOTKEY => click(WinClick::Run(DaemonCommand::CycleMode)),
        WM_TRAY_QUIT => PostQuitMessage(0),
        _ => {
            let back = lock(&SHARED).as_ref().is_some_and(|s| s.taskbar_created == message);
            if !back {
                return DefWindowProcW(hwnd, message, wparam, lparam);
            }
            show_icon(hwnd, true);
        }
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn understands_shortcuts() {
        let keys = |spec| parse_hotkey(spec).map(|(mods, key)| (mods.0 & !MOD_NOREPEAT.0, key));
        assert_eq!(keys("Ctrl+Alt+P"), Some(((MOD_CONTROL | MOD_ALT).0, 0x50)));
        assert_eq!(keys("Win+Shift+F9"), Some(((MOD_WIN | MOD_SHIFT).0, 0x78)));
        assert_eq!(keys("F12"), Some((0, 0x7B)));
        assert_eq!(keys("Ctrl+Space"), Some((MOD_CONTROL.0, 0x20)));
        // These would take a key away from every app, or aren't one.
        for spec in ["", "P", "Shift+P", "Ctrl", "Ctrl+A+B", "F13", "Ctrl+Ñ"] {
            assert_eq!(keys(spec), None, "{spec}");
        }
    }

    #[test]
    fn has_an_icon_for_every_taskbar() {
        let ico = include_bytes!("../../../apps/desktop/src-tauri/icons/icon.ico");
        for size in [16, 20, 24, 32, 40, 48] {
            assert!(image(ico, size).unwrap().starts_with(b"\x89PNG"), "{size}");
        }
    }
}
