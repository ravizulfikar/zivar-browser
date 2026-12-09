#![windows_subsystem = "windows"]

use std::ffi::OsStr;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen,
    CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect, InvalidateRect,
    LineTo, MoveToEx, RoundRect, SelectObject, SetBkMode, SetTextColor, CLEARTYPE_QUALITY,
    CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DT_CENTER, DT_LEFT, DT_SINGLELINE,
    DT_VCENTER, DT_WORDBREAK, FF_DONTCARE, FW_BOLD, FW_NORMAL, FW_SEMIBOLD, HDC, OUT_DEFAULT_PRECIS,
    PAINTSTRUCT, PS_SOLID, SRCCOPY, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, DrawIconEx, GetMessageW,
    GetSystemMetrics, LoadCursorW, LoadImageW, PostMessageW, PostQuitMessage, RegisterClassW,
    SendMessageW, TranslateMessage, CS_HREDRAW, CS_VREDRAW, DI_NORMAL, HTCAPTION, IDC_ARROW,
    IDC_HAND, IMAGE_ICON, LR_DEFAULTSIZE, LR_SHARED, MSG, SM_CXSCREEN, SM_CYSCREEN, WM_APP,
    WM_CLOSE, WM_DESTROY, WM_ERASEBKGND, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_NCLBUTTONDOWN, WM_PAINT,
    WM_SETCURSOR, WNDCLASSW, WS_POPUP, WS_VISIBLE,
};

const BROWSER_EXE: &[u8] = include_bytes!("../../target/release/zivar-browser.exe");
const WEBVIEW2_DLL: &[u8] = include_bytes!("../../target/release/WebView2Loader.dll");
const APP_ICON_ICO: &[u8] = include_bytes!("../../assets/icon.ico");

const WIN_W: i32 = 520;
const WIN_H: i32 = 348;

const WM_APP_UPDATE: u32 = WM_APP + 1;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

// Colors (COLORREF is 0x00BBGGRR)
const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

const COL_BG: COLORREF = rgb(12, 16, 23); // #0c1017
const COL_HEADER: COLORREF = rgb(19, 25, 34); // #131922
const COL_CARD: COLORREF = rgb(22, 31, 43); // #161f2b
const COL_BORDER: COLORREF = rgb(35, 50, 70); // #233246
const COL_TEXT: COLORREF = rgb(237, 244, 250); // #edf4fa
const COL_MUTED: COLORREF = rgb(130, 149, 171); // #8295ab
const COL_ACCENT: COLORREF = rgb(51, 181, 229); // Android Holo Blue #33b5e5
const COL_ACCENT_HOV: COLORREF = rgb(86, 200, 242); // #56c8f2
const COL_HOVER: COLORREF = rgb(29, 41, 58); // #1d293a
const COL_DANGER: COLORREF = rgb(229, 72, 77); // #e5484d
const COL_SUCCESS: COLORREF = rgb(51, 181, 229); // Holo Blue accent

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Ready,
    Installing,
    Done,
    Error,
}

struct InstallerState {
    stage: Stage,
    progress: i32,
    status: String,
    install_dir: PathBuf,
    create_desktop: bool,
    launch_after: bool,
    hover_close: bool,
    hover_primary: bool,
    hover_cancel: bool,
    hover_cb1: bool,
    hover_cb2: bool,
}

static STATE: Mutex<Option<InstallerState>> = Mutex::new(None);

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn default_install_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Users\Public"));
    base.join("Zivar Browser")
}

fn rect_contains(r: RECT, x: i32, y: i32) -> bool {
    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}

const RECT_CLOSE: RECT = RECT {
    left: WIN_W - 44,
    top: 8,
    right: WIN_W - 10,
    bottom: 36,
};
const RECT_CB1: RECT = RECT {
    left: 28,
    top: 196,
    right: 320,
    bottom: 222,
};
const RECT_CB2: RECT = RECT {
    left: 28,
    top: 228,
    right: 360,
    bottom: 254,
};
const RECT_CANCEL: RECT = RECT {
    left: WIN_W - 224,
    top: WIN_H - 56,
    right: WIN_W - 134,
    bottom: WIN_H - 22,
};
const RECT_PRIMARY: RECT = RECT {
    left: WIN_W - 124,
    top: WIN_H - 56,
    right: WIN_W - 24,
    bottom: WIN_H - 22,
};

fn create_font(height: i32, weight: i32) -> *mut core::ffi::c_void {
    let face = to_wide("Segoe UI");
    unsafe {
        CreateFontW(
            -height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            (DEFAULT_PITCH | FF_DONTCARE) as u32,
            face.as_ptr(),
        )
    }
}

unsafe fn draw_rounded_box(
    hdc: HDC,
    r: RECT,
    fill: COLORREF,
    border: COLORREF,
    radius: i32,
) {
    unsafe {
        let brush = CreateSolidBrush(fill);
        let pen = CreatePen(PS_SOLID, 1, border);
        let old_b = SelectObject(hdc, brush);
        let old_p = SelectObject(hdc, pen);
        RoundRect(hdc, r.left, r.top, r.right, r.bottom, radius, radius);
        SelectObject(hdc, old_b);
        SelectObject(hdc, old_p);
        DeleteObject(brush);
        DeleteObject(pen);
    }
}

unsafe fn draw_text(
    hdc: HDC,
    text: &str,
    mut r: RECT,
    color: COLORREF,
    font: *mut core::ffi::c_void,
    flags: u32,
) {
    unsafe {
        let old_f = SelectObject(hdc, font);
        SetTextColor(hdc, color);
        SetBkMode(hdc, TRANSPARENT as i32);
        let wide = to_wide(text);
        DrawTextW(hdc, wide.as_ptr(), (wide.len() - 1) as i32, &mut r, flags);
        SelectObject(hdc, old_f);
    }
}

unsafe fn draw_checkbox(
    hdc: HDC,
    r: RECT,
    checked: bool,
    hovered: bool,
    label: &str,
    font: *mut core::ffi::c_void,
) {
    unsafe {
        let box_r = RECT {
            left: r.left,
            top: r.top + 4,
            right: r.left + 17,
            bottom: r.top + 21,
        };
        let fill = if checked { COL_ACCENT } else { COL_CARD };
        let border = if checked {
            COL_ACCENT
        } else if hovered {
            COL_TEXT
        } else {
            COL_BORDER
        };
        draw_rounded_box(hdc, box_r, fill, border, 5);

        if checked {
            let pen = CreatePen(PS_SOLID, 2, rgb(20, 20, 22));
            let old_p = SelectObject(hdc, pen);
            MoveToEx(hdc, box_r.left + 4, box_r.top + 8, null_mut());
            LineTo(hdc, box_r.left + 7, box_r.top + 12);
            LineTo(hdc, box_r.left + 13, box_r.top + 5);
            SelectObject(hdc, old_p);
            DeleteObject(pen);
        }

        let txt_r = RECT {
            left: r.left + 26,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        };
        draw_text(
            hdc,
            label,
            txt_r,
            if hovered { COL_TEXT } else { rgb(215, 215, 222) },
            font,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
    }
}

fn set_progress(hwnd_raw: isize, progress: i32, status: &str) {
    if let Ok(mut guard) = STATE.lock() {
        if let Some(st) = guard.as_mut() {
            st.progress = progress;
            st.status = status.to_string();
        }
    }
    unsafe {
        PostMessageW(hwnd_raw as HWND, WM_APP_UPDATE, 0, 0);
    }
}

fn create_shortcut(lnk_path: &PathBuf, target_exe: &PathBuf, icon_path: &PathBuf) {
    let lnk = lnk_path.to_string_lossy().replace('\'', "''");
    let exe = target_exe.to_string_lossy().replace('\'', "''");
    let dir = target_exe
        .parent()
        .map(|p| p.to_string_lossy().replace('\'', "''"))
        .unwrap_or_default();
    let ico = icon_path.to_string_lossy().replace('\'', "''");
    let ps = format!(
        "$ws = New-Object -ComObject WScript.Shell; \
         $s = $ws.CreateShortcut('{lnk}'); \
         $s.TargetPath = '{exe}'; \
         $s.WorkingDirectory = '{dir}'; \
         $s.IconLocation = '{ico},0'; \
         $s.Description = 'Zivar Browser'; \
         $s.Save()"
    );
    let _ = Command::new("powershell.exe")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
        .creation_flags(CREATE_NO_WINDOW)
        .status();
}

fn register_uninstaller(install_dir: &PathBuf, exe_path: &PathBuf, uninstall_cmd: &PathBuf) {
    let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\ZivarBrowser";
    let dir_s = install_dir.to_string_lossy().to_string();
    let exe_s = exe_path.to_string_lossy().to_string();
    let uninst_s = format!("cmd.exe /c \"{}\"", uninstall_cmd.to_string_lossy());
    let size_kb = ((BROWSER_EXE.len() + WEBVIEW2_DLL.len() + APP_ICON_ICO.len()) / 1024).to_string();

    let entries = [
        ("DisplayName", "REG_SZ", "Zivar Browser"),
        ("Publisher", "REG_SZ", "Zivar"),
        ("DisplayVersion", "REG_SZ", "0.3.1"),
        ("InstallLocation", "REG_SZ", &dir_s),
        ("DisplayIcon", "REG_SZ", &exe_s),
        ("UninstallString", "REG_SZ", &uninst_s),
        ("EstimatedSize", "REG_DWORD", &size_kb),
        ("NoModify", "REG_DWORD", "1"),
        ("NoRepair", "REG_DWORD", "1"),
    ];

    for (name, kind, val) in entries {
        let _ = Command::new("reg.exe")
            .args(["add", key, "/v", name, "/t", kind, "/d", val, "/f"])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
}

fn start_install(hwnd: HWND) {
    let (install_dir, create_desktop, launch_after) = {
        let mut guard = STATE.lock().unwrap();
        let st = guard.as_mut().unwrap();
        if st.stage != Stage::Ready {
            return;
        }
        st.stage = Stage::Installing;
        st.progress = 8;
        st.status = "Preparing installation folder...".to_string();
        (st.install_dir.clone(), st.create_desktop, st.launch_after)
    };
    unsafe {
        InvalidateRect(hwnd, null(), 0);
    }

    let hwnd_raw = hwnd as isize;
    thread::spawn(move || {
        // Stop any running instance so exe can be overwritten cleanly
        let _ = Command::new("taskkill.exe")
            .args(["/F", "/IM", "zivar-browser.exe"])
            .creation_flags(CREATE_NO_WINDOW)
            .status();

        set_progress(hwnd_raw, 18, "Creating install directory...");
        if let Err(e) = fs::create_dir_all(&install_dir) {
            finish_error(hwnd_raw, &format!("Failed to create folder: {e}"));
            return;
        }
        thread::sleep(Duration::from_millis(160));

        set_progress(hwnd_raw, 45, "Installing Zivar Browser engine...");
        let exe_path = install_dir.join("zivar-browser.exe");
        if let Err(e) = fs::write(&exe_path, BROWSER_EXE) {
            finish_error(hwnd_raw, &format!("Failed to write zivar-browser.exe: {e}"));
            return;
        }

        set_progress(hwnd_raw, 65, "Installing WebView2 runtime loader & icon...");
        let dll_path = install_dir.join("WebView2Loader.dll");
        if let Err(e) = fs::write(&dll_path, WEBVIEW2_DLL) {
            finish_error(hwnd_raw, &format!("Failed to write WebView2Loader.dll: {e}"));
            return;
        }
        let ico_path = install_dir.join("icon_v2.ico");
        let _ = fs::write(&ico_path, APP_ICON_ICO);

        // Write clean uninstaller script
        let uninstall_cmd = install_dir.join("uninstall.cmd");
        let script = format!(
            "@echo off\r\n\
             taskkill /F /IM zivar-browser.exe >nul 2>&1\r\n\
             del /F /Q \"%USERPROFILE%\\Desktop\\Zivar Browser.lnk\" >nul 2>&1\r\n\
             del /F /Q \"%APPDATA%\\Microsoft\\Windows\\Start Menu\\Programs\\Zivar Browser.lnk\" >nul 2>&1\r\n\
             reg delete \"HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\ZivarBrowser\" /f >nul 2>&1\r\n\
             start \"\" /b cmd /c \"timeout /t 1 /nobreak >nul & rmdir /S /Q \\\"{}\\\"\"\r\n",
            install_dir.to_string_lossy()
        );
        let _ = fs::write(&uninstall_cmd, script);

        set_progress(hwnd_raw, 82, "Creating Start Menu & Desktop shortcuts...");
        if let Some(appdata) = std::env::var_os("APPDATA") {
            let start_lnk = PathBuf::from(appdata)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs")
                .join("Zivar Browser.lnk");
            create_shortcut(&start_lnk, &exe_path, &ico_path);
        }
        if create_desktop {
            if let Some(profile) = std::env::var_os("USERPROFILE") {
                let desk_lnk = PathBuf::from(profile)
                    .join("Desktop")
                    .join("Zivar Browser.lnk");
                create_shortcut(&desk_lnk, &exe_path, &ico_path);
            }
        }

        set_progress(hwnd_raw, 94, "Registering Zivar Browser in Windows...");
        register_uninstaller(&install_dir, &ico_path, &uninstall_cmd);
        let _ = Command::new("ie4uinit.exe")
            .args(["-show"])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
        thread::sleep(Duration::from_millis(160));

        if let Ok(mut guard) = STATE.lock() {
            if let Some(st) = guard.as_mut() {
                st.stage = Stage::Done;
                st.progress = 100;
                st.status = "Zivar Browser is ready to use.".to_string();
            }
        }
        unsafe {
            PostMessageW(hwnd_raw as HWND, WM_APP_UPDATE, 0, 0);
        }

        if launch_after {
            let _ = Command::new(&exe_path).current_dir(&install_dir).spawn();
            thread::sleep(Duration::from_millis(350));
            unsafe {
                PostMessageW(hwnd_raw as HWND, WM_CLOSE, 0, 0);
            }
        }
    });
}

fn finish_error(hwnd_raw: isize, msg: &str) {
    if let Ok(mut guard) = STATE.lock() {
        if let Some(st) = guard.as_mut() {
            st.stage = Stage::Error;
            st.status = msg.to_string();
        }
    }
    unsafe {
        PostMessageW(hwnd_raw as HWND, WM_APP_UPDATE, 0, 0);
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_APP_UPDATE => {
            unsafe { InvalidateRect(hwnd, null(), 0) };
            0
        }
        WM_SETCURSOR => {
            let is_hand = STATE
                .lock()
                .ok()
                .and_then(|g| {
                    g.as_ref().map(|s| {
                        s.hover_close
                            || s.hover_primary
                            || s.hover_cancel
                            || (s.stage == Stage::Ready && (s.hover_cb1 || s.hover_cb2))
                    })
                })
                .unwrap_or(false);
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::SetCursor(LoadCursorW(
                    null_mut(),
                    if is_hand { IDC_HAND } else { IDC_ARROW },
                ));
            }
            1
        }
        WM_MOUSEMOVE => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let mut changed = false;
            if let Ok(mut guard) = STATE.lock() {
                if let Some(st) = guard.as_mut() {
                    let hc = rect_contains(RECT_CLOSE, x, y);
                    let hp = rect_contains(RECT_PRIMARY, x, y);
                    let hx = (st.stage == Stage::Ready || st.stage == Stage::Done)
                        && rect_contains(RECT_CANCEL, x, y);
                    let h1 = st.stage == Stage::Ready && rect_contains(RECT_CB1, x, y);
                    let h2 = st.stage == Stage::Ready && rect_contains(RECT_CB2, x, y);
                    if hc != st.hover_close
                        || hp != st.hover_primary
                        || hx != st.hover_cancel
                        || h1 != st.hover_cb1
                        || h2 != st.hover_cb2
                    {
                        st.hover_close = hc;
                        st.hover_primary = hp;
                        st.hover_cancel = hx;
                        st.hover_cb1 = h1;
                        st.hover_cb2 = h2;
                        changed = true;
                    }
                }
            }
            if changed {
                unsafe { InvalidateRect(hwnd, null(), 0) };
            }
            0
        }
        WM_LBUTTONDOWN => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;

            if rect_contains(RECT_CLOSE, x, y) {
                unsafe { DestroyWindow(hwnd) };
                return 0;
            }

            let stage = STATE.lock().unwrap().as_ref().unwrap().stage;
            match stage {
                Stage::Ready => {
                    if rect_contains(RECT_CB1, x, y) {
                        if let Some(st) = STATE.lock().unwrap().as_mut() {
                            st.create_desktop = !st.create_desktop;
                        }
                        unsafe { InvalidateRect(hwnd, null(), 0) };
                        return 0;
                    }
                    if rect_contains(RECT_CB2, x, y) {
                        if let Some(st) = STATE.lock().unwrap().as_mut() {
                            st.launch_after = !st.launch_after;
                        }
                        unsafe { InvalidateRect(hwnd, null(), 0) };
                        return 0;
                    }
                    if rect_contains(RECT_CANCEL, x, y) {
                        unsafe { DestroyWindow(hwnd) };
                        return 0;
                    }
                    if rect_contains(RECT_PRIMARY, x, y) {
                        start_install(hwnd);
                        return 0;
                    }
                }
                Stage::Done => {
                    if rect_contains(RECT_CANCEL, x, y) {
                        unsafe { DestroyWindow(hwnd) };
                        return 0;
                    }
                    if rect_contains(RECT_PRIMARY, x, y) {
                        let dir = STATE.lock().unwrap().as_ref().unwrap().install_dir.clone();
                        let exe = dir.join("zivar-browser.exe");
                        let _ = Command::new(&exe).current_dir(&dir).spawn();
                        unsafe { DestroyWindow(hwnd) };
                        return 0;
                    }
                }
                Stage::Error => {
                    if rect_contains(RECT_PRIMARY, x, y) {
                        unsafe { DestroyWindow(hwnd) };
                        return 0;
                    }
                }
                Stage::Installing => {}
            }

            if y <= 46 {
                unsafe {
                    ReleaseCapture();
                    SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION as WPARAM, 0);
                }
            }
            0
        }
        WM_PAINT => {
            unsafe {
                let mut ps: PAINTSTRUCT = core::mem::zeroed();
                let hdc = BeginPaint(hwnd, &mut ps);
                let mem_dc = CreateCompatibleDC(hdc);
                let mem_bmp = CreateCompatibleBitmap(hdc, WIN_W, WIN_H);
                let old_bmp = SelectObject(mem_dc, mem_bmp);

                // Base background
                let full_r = RECT {
                    left: 0,
                    top: 0,
                    right: WIN_W,
                    bottom: WIN_H,
                };
                let bg_b = CreateSolidBrush(COL_BG);
                FillRect(mem_dc, &full_r, bg_b);
                DeleteObject(bg_b);

                // Header bar
                let hdr_r = RECT {
                    left: 0,
                    top: 0,
                    right: WIN_W,
                    bottom: 44,
                };
                let hdr_b = CreateSolidBrush(COL_HEADER);
                FillRect(mem_dc, &hdr_r, hdr_b);
                DeleteObject(hdr_b);

                // Header separator line
                let sep_pen = CreatePen(PS_SOLID, 1, COL_BORDER);
                let old_sp = SelectObject(mem_dc, sep_pen);
                MoveToEx(mem_dc, 0, 44, null_mut());
                LineTo(mem_dc, WIN_W, 44);
                SelectObject(mem_dc, old_sp);
                DeleteObject(sep_pen);

                let f_brand = create_font(13, FW_SEMIBOLD as i32);
                let f_title = create_font(22, FW_BOLD as i32);
                let f_body = create_font(13, FW_NORMAL as i32);
                let f_small = create_font(12, FW_NORMAL as i32);
                let f_btn = create_font(13, FW_SEMIBOLD as i32);

                // Small icon in header + larger hero icon
                let hinst = GetModuleHandleW(null());
                let icon_sm = LoadImageW(hinst, 1 as *const u16, IMAGE_ICON, 18, 18, LR_SHARED);
                let icon_lg = LoadImageW(hinst, 1 as *const u16, IMAGE_ICON, 48, 48, LR_SHARED);
                if !icon_sm.is_null() {
                    DrawIconEx(mem_dc, 16, 13, icon_sm, 18, 18, 0, null_mut(), DI_NORMAL);
                }
                draw_text(
                    mem_dc,
                    "Zivar Browser Setup",
                    RECT {
                        left: 42,
                        top: 0,
                        right: 260,
                        bottom: 44,
                    },
                    COL_TEXT,
                    f_brand,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                );

                // Snapshot state
                let st = STATE.lock().unwrap();
                let st = st.as_ref().unwrap();

                // Close button
                if st.hover_close {
                    draw_rounded_box(mem_dc, RECT_CLOSE, COL_DANGER, COL_DANGER, 8);
                }
                draw_text(
                    mem_dc,
                    "×",
                    RECT_CLOSE,
                    if st.hover_close { COL_TEXT } else { COL_MUTED },
                    f_title,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );

                // Hero icon & heading
                if !icon_lg.is_null() {
                    DrawIconEx(mem_dc, 28, 66, icon_lg, 48, 48, 0, null_mut(), DI_NORMAL);
                }

                let heading = match st.stage {
                    Stage::Ready => "Install Zivar Browser",
                    Stage::Installing => "Installing Zivar Browser...",
                    Stage::Done => "Zivar Browser Installed",
                    Stage::Error => "Installation Failed",
                };
                let subtitle = match st.stage {
                    Stage::Ready => "Fast, private multi-session desktop browser powered by Rust & WebView2.",
                    Stage::Installing => "Please wait a moment while Zivar Browser is set up on your PC.",
                    Stage::Done => "Shortcuts created and registered in Windows Apps.",
                    Stage::Error => "An error occurred while writing files.",
                };

                draw_text(
                    mem_dc,
                    heading,
                    RECT {
                        left: 90,
                        top: 64,
                        right: WIN_W - 24,
                        bottom: 94,
                    },
                    COL_TEXT,
                    f_title,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                );
                draw_text(
                    mem_dc,
                    subtitle,
                    RECT {
                        left: 90,
                        top: 94,
                        right: WIN_W - 24,
                        bottom: 132,
                    },
                    COL_MUTED,
                    f_body,
                    DT_LEFT | DT_WORDBREAK,
                );

                match st.stage {
                    Stage::Ready => {
                        // Install path pill card
                        let path_r = RECT {
                            left: 28,
                            top: 142,
                            right: WIN_W - 28,
                            bottom: 180,
                        };
                        draw_rounded_box(mem_dc, path_r, COL_CARD, COL_BORDER, 8);
                        let path_str = format!("Folder:  {}", st.install_dir.to_string_lossy());
                        draw_text(
                            mem_dc,
                            &path_str,
                            RECT {
                                left: 40,
                                top: 142,
                                right: WIN_W - 40,
                                bottom: 180,
                            },
                            COL_MUTED,
                            f_small,
                            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                        );

                        draw_checkbox(
                            mem_dc,
                            RECT_CB1,
                            st.create_desktop,
                            st.hover_cb1,
                            "Create Desktop shortcut",
                            f_body,
                        );
                        draw_checkbox(
                            mem_dc,
                            RECT_CB2,
                            st.launch_after,
                            st.hover_cb2,
                            "Launch Zivar Browser after install",
                            f_body,
                        );

                        // Cancel button
                        draw_rounded_box(
                            mem_dc,
                            RECT_CANCEL,
                            if st.hover_cancel { COL_HOVER } else { COL_CARD },
                            COL_BORDER,
                            8,
                        );
                        draw_text(
                            mem_dc,
                            "Cancel",
                            RECT_CANCEL,
                            COL_TEXT,
                            f_btn,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                        );

                        // Install button
                        let p_col = if st.hover_primary {
                            COL_ACCENT_HOV
                        } else {
                            COL_ACCENT
                        };
                        draw_rounded_box(mem_dc, RECT_PRIMARY, p_col, p_col, 8);
                        draw_text(
                            mem_dc,
                            "Install",
                            RECT_PRIMARY,
                            rgb(20, 20, 22),
                            f_btn,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                        );
                    }
                    Stage::Installing => {
                        let track_r = RECT {
                            left: 28,
                            top: 168,
                            right: WIN_W - 28,
                            bottom: 180,
                        };
                        draw_rounded_box(mem_dc, track_r, COL_CARD, COL_BORDER, 8);

                        let fill_w = ((WIN_W - 56) * st.progress.clamp(4, 100)) / 100;
                        let fill_r = RECT {
                            left: 28,
                            top: 168,
                            right: 28 + fill_w,
                            bottom: 180,
                        };
                        draw_rounded_box(mem_dc, fill_r, COL_ACCENT, COL_ACCENT, 8);

                        let pct_txt = format!("{}%  —  {}", st.progress, st.status);
                        draw_text(
                            mem_dc,
                            &pct_txt,
                            RECT {
                                left: 28,
                                top: 192,
                                right: WIN_W - 28,
                                bottom: 218,
                            },
                            COL_MUTED,
                            f_body,
                            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                        );
                    }
                    Stage::Done => {
                        let done_r = RECT {
                            left: 28,
                            top: 150,
                            right: WIN_W - 28,
                            bottom: 204,
                        };
                        draw_rounded_box(mem_dc, done_r, COL_CARD, COL_SUCCESS, 10);
                        draw_text(
                            mem_dc,
                            "✓  Installation complete! Zivar Browser is ready.",
                            RECT {
                                left: 44,
                                top: 150,
                                right: WIN_W - 44,
                                bottom: 204,
                            },
                            COL_TEXT,
                            f_brand,
                            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                        );

                        draw_rounded_box(
                            mem_dc,
                            RECT_CANCEL,
                            if st.hover_cancel { COL_HOVER } else { COL_CARD },
                            COL_BORDER,
                            8,
                        );
                        draw_text(
                            mem_dc,
                            "Close",
                            RECT_CANCEL,
                            COL_TEXT,
                            f_btn,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                        );

                        let p_col = if st.hover_primary {
                            COL_ACCENT_HOV
                        } else {
                            COL_ACCENT
                        };
                        draw_rounded_box(mem_dc, RECT_PRIMARY, p_col, p_col, 8);
                        draw_text(
                            mem_dc,
                            "Launch",
                            RECT_PRIMARY,
                            rgb(10, 16, 24),
                            f_btn,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                        );
                    }
                    Stage::Error => {
                        let err_r = RECT {
                            left: 28,
                            top: 150,
                            right: WIN_W - 28,
                            bottom: 224,
                        };
                        draw_rounded_box(mem_dc, err_r, COL_CARD, COL_DANGER, 10);
                        draw_text(
                            mem_dc,
                            &st.status,
                            RECT {
                                left: 42,
                                top: 160,
                                right: WIN_W - 42,
                                bottom: 214,
                            },
                            COL_TEXT,
                            f_small,
                            DT_LEFT | DT_WORDBREAK,
                        );

                        draw_rounded_box(
                            mem_dc,
                            RECT_PRIMARY,
                            if st.hover_primary { COL_HOVER } else { COL_CARD },
                            COL_BORDER,
                            8,
                        );
                        draw_text(
                            mem_dc,
                            "Close",
                            RECT_PRIMARY,
                            COL_TEXT,
                            f_btn,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                        );
                    }
                }

                // Footer version note
                draw_text(
                    mem_dc,
                    "v0.3.1 · x64 Windows",
                    RECT {
                        left: 28,
                        top: WIN_H - 48,
                        right: 220,
                        bottom: WIN_H - 22,
                    },
                    COL_MUTED,
                    f_small,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                );

                // Subtle 1px outer frame border
                let frame_pen = CreatePen(PS_SOLID, 1, COL_BORDER);
                let old_fp = SelectObject(mem_dc, frame_pen);
                let pts = [
                    POINT { x: 0, y: 0 },
                    POINT { x: WIN_W - 1, y: 0 },
                    POINT { x: WIN_W - 1, y: WIN_H - 1 },
                    POINT { x: 0, y: WIN_H - 1 },
                    POINT { x: 0, y: 0 },
                ];
                MoveToEx(mem_dc, pts[0].x, pts[0].y, null_mut());
                for p in &pts[1..] {
                    LineTo(mem_dc, p.x, p.y);
                }
                SelectObject(mem_dc, old_fp);
                DeleteObject(frame_pen);

                DeleteObject(f_brand);
                DeleteObject(f_title);
                DeleteObject(f_body);
                DeleteObject(f_small);
                DeleteObject(f_btn);

                BitBlt(hdc, 0, 0, WIN_W, WIN_H, mem_dc, 0, 0, SRCCOPY);
                SelectObject(mem_dc, old_bmp);
                DeleteObject(mem_bmp);
                DeleteDC(mem_dc);
                EndPaint(hwnd, &ps);
            }
            0
        }
        WM_CLOSE => {
            unsafe { DestroyWindow(hwnd) };
            0
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn main() {
    *STATE.lock().unwrap() = Some(InstallerState {
        stage: Stage::Ready,
        progress: 0,
        status: String::new(),
        install_dir: default_install_dir(),
        create_desktop: true,
        launch_after: true,
        hover_close: false,
        hover_primary: false,
        hover_cancel: false,
        hover_cb1: false,
        hover_cb2: false,
    });

    unsafe {
        let hinst = GetModuleHandleW(null());
        let cls_name = to_wide("ZivarBrowserSetupClass");
        let win_title = to_wide("Zivar Browser Setup");

        let icon = LoadImageW(
            hinst,
            1 as *const u16,
            IMAGE_ICON,
            0,
            0,
            LR_DEFAULTSIZE | LR_SHARED,
        );

        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: icon,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: cls_name.as_ptr(),
        };
        RegisterClassW(&wc);

        let screen_w = GetSystemMetrics(SM_CXSCREEN);
        let screen_h = GetSystemMetrics(SM_CYSCREEN);
        let x = (screen_w - WIN_W) / 2;
        let y = (screen_h - WIN_H) / 2;

        let hwnd = CreateWindowExW(
            0,
            cls_name.as_ptr(),
            win_title.as_ptr(),
            WS_POPUP | WS_VISIBLE,
            x,
            y,
            WIN_W,
            WIN_H,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );

        if hwnd.is_null() {
            return;
        }

        // Enable Windows 11 rounded corners if supported
        let corner_pref: u32 = 2; // DWMWCP_ROUND
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            &corner_pref as *const u32 as *const core::ffi::c_void,
            core::mem::size_of::<u32>() as u32,
        );

        let mut msg: MSG = core::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
