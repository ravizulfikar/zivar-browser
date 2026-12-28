//! Zivar without its window. While downloads go on after the window was closed, all pages are gone
//! and only an icon beside the clock is left. A window that is never shown receives what Windows
//! has to say about that icon and about the clipboard.

use std::cell::RefCell;
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, RemoveClipboardFormatListener,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
use windows::Win32::UI::Shell::{
    ExtractIconExW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_USER, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIN_BALLOONUSERCLICK,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow,
    FindWindowW, GetCursorPos, GetWindowThreadProcessId, HICON, MF_STRING, PostMessageW, RegisterClassW,
    RegisterWindowMessageW, SetForegroundWindow, SetWindowTextW, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu,
    WINDOW_EX_STYLE, WM_APP, WM_CLIPBOARDUPDATE, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSW, WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR, w};

const CLASS: PCWSTR = w!("ZivarBrowserBackground");
/// From the icon beside the clock.
const ON_ICON: u32 = WM_APP + 1;
/// From a new Zivar, which wants to take over.
const HAND_OVER: u32 = WM_APP + 2;
const TEXT: u32 = 13;
/// Longer texts are no links.
const LONGEST_LINK: usize = 4096;

#[derive(Debug, Clone, PartialEq)]
pub enum BackgroundEvent {
    /// The person wants the window back.
    Open,
    /// Another Zivar was started and waits until this one is gone.
    HandOver,
    Quit,
    /// A click on a message beside the clock.
    MessageClicked,
    /// The person copied this text, in any program.
    Copied(String),
}

type Tell = Box<dyn Fn(BackgroundEvent)>;

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

#[derive(Default)]
struct State {
    tell: Option<Tell>,
    /// Set while the icon is shown.
    tip: Option<String>,
    icon: HICON,
}

/// Belongs to the thread that made it, which has to go on reading messages.
pub struct Background {
    window: HWND,
    listens: bool,
}

impl Background {
    pub fn new(tell: impl Fn(BackgroundEvent) + 'static) -> windows::core::Result<Self> {
        STATE.with_borrow_mut(|state| state.tell = Some(Box::new(tell)));
        unsafe {
            let program = GetModuleHandleW(None)?.into();
            // Fails when an earlier one is still registered, which is as good.
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(receive), hInstance: program, lpszClassName: CLASS, ..Default::default() });
            let window = CreateWindowExW(WINDOW_EX_STYLE(0), CLASS, None, WS_POPUP, 0, 0, 0, 0, None, None, Some(program), None)?;
            Ok(Self { window, listens: false })
        }
    }

    /// Tells about what the person copies from now on.
    pub fn listen(&mut self, listens: bool) {
        if listens != self.listens {
            let changed = unsafe { if listens { AddClipboardFormatListener(self.window) } else { RemoveClipboardFormatListener(self.window) } };
            if changed.is_ok() {
                self.listens = listens;
            }
        }
    }

    /// Shows the icon, and lets a new Zivar find this one.
    pub fn show_icon(&self, tip: &str) {
        STATE.with_borrow_mut(|state| {
            state.tip = Some(tip.to_string());
            if state.icon.is_invalid() {
                state.icon = program_icon();
            }
        });
        let _ = unsafe { SetWindowTextW(self.window, &title()) };
        add_icon(self.window);
    }

    pub fn set_tip(&self, tip: &str) {
        let differs = STATE.with_borrow_mut(|state| state.tip.replace(tip.to_string()).as_deref() != Some(tip));
        if differs {
            let mut data = icon_data(self.window);
            data.uFlags = NIF_TIP;
            write(&mut data.szTip, tip);
            let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
        }
    }

    pub fn say(&self, title: &str, text: &str) {
        let mut data = icon_data(self.window);
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = NIIF_USER;
        write(&mut data.szInfoTitle, title);
        write(&mut data.szInfo, text);
        let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
    }
}

impl Drop for Background {
    fn drop(&mut self) {
        let icon = STATE.with_borrow_mut(|state| {
            state.tell = None;
            state.tip.take().map(|_| std::mem::take(&mut state.icon))
        });
        unsafe {
            if let Some(icon) = icon {
                let _ = Shell_NotifyIconW(NIM_DELETE, &icon_data(self.window));
                let _ = DestroyIcon(icon);
            }
            self.listen(false);
            let _ = DestroyWindow(self.window);
        }
    }
}

/// Two Zivars with other data have nothing to do with each other, so the folder is in the name.
pub fn title() -> HSTRING {
    let dir = crate::storage::app_data_dir();
    let mut text: Vec<u16> = dir.as_os_str().encode_wide().collect();
    text.truncate(300);
    HSTRING::from_wide(&text)
}

/// Asks a Zivar without a window to leave its downloads to this one, and waits until it did.
pub fn take_over() {
    unsafe {
        let Ok(window) = FindWindowW(CLASS, &title()) else { return };
        let mut id = 0;
        GetWindowThreadProcessId(window, Some(&mut id));
        let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, id) else { return };
        if PostMessageW(Some(window), HAND_OVER, WPARAM(0), LPARAM(0)).is_ok() {
            WaitForSingleObject(process, Duration::from_secs(15).as_millis() as u32);
        }
        let _ = CloseHandle(process);
    }
}

fn program_icon() -> HICON {
    let Ok(program) = std::env::current_exe() else { return HICON::default() };
    let path = HSTRING::from(program.as_os_str());
    let mut icon = HICON::default();
    unsafe { ExtractIconExW(&path, 0, None, Some(&mut icon), 1) };
    icon
}

fn icon_data(window: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: window, uID: 1, ..Default::default() }
}

fn add_icon(window: HWND) {
    let shown = STATE.with_borrow(|state| state.tip.clone().map(|tip| (tip, state.icon)));
    if let Some((tip, icon)) = shown {
        let mut data = icon_data(window);
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        data.uCallbackMessage = ON_ICON;
        data.hIcon = icon;
        write(&mut data.szTip, &tip);
        let _ = unsafe { Shell_NotifyIconW(NIM_ADD, &data) };
    }
}

/// Fills a field of a fixed length, which has to end with a zero.
fn write(field: &mut [u16], text: &str) {
    let text: Vec<u16> = text.encode_utf16().take(field.len() - 1).collect();
    field.fill(0);
    field[..text.len()].copy_from_slice(&text);
}

fn tell(event: BackgroundEvent) {
    STATE.with_borrow(|state| {
        if let Some(tell) = &state.tell {
            tell(event);
        }
    });
}

unsafe extern "system" fn receive(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        ON_ICON => match lparam.0 as u32 & 0xffff {
            WM_LBUTTONUP => tell(BackgroundEvent::Open),
            WM_RBUTTONUP => show_menu(window),
            NIN_BALLOONUSERCLICK => tell(BackgroundEvent::MessageClicked),
            _ => {}
        },
        HAND_OVER => tell(BackgroundEvent::HandOver),
        WM_CLIPBOARDUPDATE => {
            if let Some(text) = copied_text(window) {
                tell(BackgroundEvent::Copied(text));
            }
        }
        // The taskbar was started anew and forgot its icons.
        message if message == unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) } => add_icon(window),
        _ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
    LRESULT(0)
}

fn show_menu(window: HWND) {
    let mut at = POINT::default();
    let picked = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(menu, MF_STRING, 1, &HSTRING::from(crate::lang::say("Open Zivar")));
        let _ = AppendMenuW(menu, MF_STRING, 2, &HSTRING::from(crate::lang::say("Pause downloads and quit")));
        let _ = GetCursorPos(&mut at);
        // Without these two the menu would stay when the person clicks elsewhere.
        let _ = SetForegroundWindow(window);
        let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, at.x, at.y, None, window, None);
        let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        picked.0
    };
    match picked {
        1 => tell(BackgroundEvent::Open),
        2 => tell(BackgroundEvent::Quit),
        _ => {}
    }
}

/// The text on the clipboard, unless it is long or the program that put it there wants it to be
/// left alone, as password managers do.
fn copied_text(window: HWND) -> Option<String> {
    unsafe {
        let is_private = IsClipboardFormatAvailable(RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"))).is_ok();
        if is_private || IsClipboardFormatAvailable(TEXT).is_err() {
            return None;
        }
        // Another program may still have it open.
        (0..5).find(|&attempt| {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(20));
            }
            OpenClipboard(Some(window)).is_ok()
        })?;
        let text = read_text();
        let _ = CloseClipboard();
        text
    }
}

unsafe fn read_text() -> Option<String> {
    unsafe {
        let data = windows::Win32::Foundation::HGLOBAL(GetClipboardData(TEXT).ok()?.0);
        let size = GlobalSize(data) / 2;
        let start: *const c_void = GlobalLock(data);
        if start.is_null() {
            return None;
        }
        let units = std::slice::from_raw_parts(start.cast::<u16>(), size.min(LONGEST_LINK + 1));
        let end = units.iter().position(|&unit| unit == 0);
        let text = end.map(|end| String::from_utf16_lossy(&units[..end]));
        let _ = GlobalUnlock(data);
        text.filter(|text| !text.trim().is_empty())
    }
}
