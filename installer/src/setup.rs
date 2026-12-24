//! Puts Zivar on the computer and takes it off again. Nothing here knows about the window.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::null_mut;
use std::thread;
use std::time::Duration;

use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_DWORD, REG_SZ, RegDeleteTreeW, RegSetKeyValueW,
};
use windows_sys::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Programs, SHGetKnownFolderPath};
use windows_sys::core::GUID;

use crate::identity;
use crate::text::Text;

pub const WEBSITE: &str = "https://zivar.my.id";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

static BROWSER_EXE: &[u8] = include_bytes!("../../target/release/zivar-browser.exe");
static WEBVIEW2_DLL: &[u8] = include_bytes!("../../target/release/WebView2Loader.dll");
static APP_ICON: &[u8] = include_bytes!("../../assets/icon.ico");

const BROWSER_NAME: &str = "zivar-browser.exe";
const UNINSTALLER_NAME: &str = "uninstall.exe";
/// Renamed when the logo changes, because Explorer caches icons by file name.
const ICON_NAME: &str = "icon_v3.ico";
const OLD_ICON_NAME: &str = "icon_v2.ico";
const SHORTCUT_NAME: &str = "Zivar Browser.lnk";
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\ZivarBrowser";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn to_wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(Some(0)).collect()
}

pub fn install_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Users\Public"))
        .join("Zivar Browser")
}

pub fn browser_path() -> PathBuf {
    install_dir().join(BROWSER_NAME)
}

pub fn desktop_shortcut_exists() -> bool {
    known_folder(&FOLDERID_Desktop).is_some_and(|dir| dir.join(SHORTCUT_NAME).exists())
}

/// The uninstaller is a copy of this program, so its own name also says what it is for.
pub fn runs_as_uninstaller() -> bool {
    std::env::args().any(|arg| arg.eq_ignore_ascii_case("/uninstall"))
        || std::env::current_exe()
            .is_ok_and(|exe| exe.file_name().is_some_and(|n| n.eq_ignore_ascii_case(UNINSTALLER_NAME)))
}

/// Installs or updates Zivar. `Ok(false)` means everything but the shortcuts worked.
pub fn install(desktop: bool, text: &Text, progress: &dyn Fn(u32)) -> Result<bool, String> {
    let dir = install_dir();
    let browser = dir.join(BROWSER_NAME);
    let icon = dir.join(ICON_NAME);
    let cannot_write = |path: &Path, e: io::Error| format!("{}\n{}\n{e}", text.cannot_write, path.display());

    fs::create_dir_all(&dir).map_err(|e| cannot_write(&dir, e))?;
    close_browser(&browser);
    progress(15);

    write_file(&browser, BROWSER_EXE).map_err(|e| cannot_write(&browser, e))?;
    progress(45);
    let loader = dir.join("WebView2Loader.dll");
    write_file(&loader, WEBVIEW2_DLL).map_err(|e| cannot_write(&loader, e))?;
    write_file(&icon, APP_ICON).map_err(|e| cannot_write(&icon, e))?;

    let uninstaller = dir.join(UNINSTALLER_NAME);
    std::env::current_exe()
        .and_then(fs::read)
        .and_then(|program| write_file(&uninstaller, &program))
        .map_err(|e| cannot_write(&uninstaller, e))?;
    // Versions up to 0.3.1 used a script and an older icon.
    let _ = fs::remove_file(dir.join("uninstall.cmd"));
    let _ = fs::remove_file(dir.join(OLD_ICON_NAME));
    progress(65);

    register(&dir, &uninstaller, &icon).map_err(|e| format!("{}\n{e}", text.cannot_register))?;
    progress(75);

    let mut shortcuts = vec![known_folder(&FOLDERID_Programs)];
    if desktop {
        shortcuts.push(known_folder(&FOLDERID_Desktop));
    }
    let mut all_made = true;
    for folder in shortcuts {
        all_made &= folder.is_some_and(|f| create_shortcut(&f.join(SHORTCUT_NAME), &browser, &icon));
    }
    let _ = identity::add(&dir);
    progress(95);
    // Makes Explorer pick up a changed icon.
    let _ = hidden("ie4uinit.exe").arg("-show").status();
    progress(100);
    Ok(all_made)
}

/// Removes the program but not the person's data. Only files that the installer wrote are
/// deleted; the uninstaller itself is left for `remove_self`.
pub fn uninstall(text: &Text, progress: &dyn Fn(u32)) -> Result<(), String> {
    let dir = install_dir();
    close_browser(&dir.join(BROWSER_NAME));
    identity::remove(&dir);
    progress(30);

    for name in [BROWSER_NAME, "WebView2Loader.dll", ICON_NAME, OLD_ICON_NAME, "uninstall.cmd"] {
        let path = dir.join(name);
        retry(|| match fs::remove_file(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        })
        .map_err(|e| format!("{}\n{}\n{e}", text.cannot_remove, path.display()))?;
    }
    progress(70);

    for folder in [known_folder(&FOLDERID_Programs), known_folder(&FOLDERID_Desktop)] {
        if let Some(folder) = folder {
            let _ = fs::remove_file(folder.join(SHORTCUT_NAME));
        }
    }
    unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, to_wide(UNINSTALL_KEY).as_ptr()) };
    progress(100);
    Ok(())
}

/// Windows cannot delete a running program, so a hidden command does it after this one
/// exits. `rmdir` without `/s` leaves the folder alone if anything else is in it.
pub fn remove_self() {
    let dir = install_dir();
    let command = format!(
        "/d /c \"ping -n 3 127.0.0.1 >nul & del /f /q \"{}\" & rmdir \"{}\"\"",
        dir.join(UNINSTALLER_NAME).display(),
        dir.display()
    );
    let _ = hidden("cmd.exe").raw_arg(command).current_dir(std::env::temp_dir()).spawn();
}

/// Asks Zivar to close so it can save its tabs, and forces it only if it stays open.
fn close_browser(browser: &Path) {
    if !is_locked(browser) {
        return;
    }
    let _ = hidden("taskkill.exe").args(["/IM", BROWSER_NAME]).status();
    for _ in 0..30 {
        if !is_locked(browser) {
            return;
        }
        thread::sleep(Duration::from_millis(100));
    }
    let _ = hidden("taskkill.exe").args(["/F", "/IM", BROWSER_NAME]).status();
}

/// Windows refuses to open a running program for writing.
fn is_locked(path: &Path) -> bool {
    path.exists() && fs::OpenOptions::new().write(true).open(path).is_err()
}

/// Writes next to the old file first, so a full disk cannot leave half a program behind.
pub fn write_file(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut partial = path.as_os_str().to_owned();
    partial.push(".new");
    let result = fs::write(&partial, data).and_then(|()| retry(|| fs::rename(&partial, path)));
    if result.is_err() {
        let _ = fs::remove_file(&partial);
    }
    result
}

/// A program that just closed can stay locked for a moment.
fn retry(action: impl Fn() -> io::Result<()>) -> io::Result<()> {
    for _ in 0..20 {
        if action().is_ok() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(100));
    }
    action()
}

fn register(dir: &Path, uninstaller: &Path, icon: &Path) -> io::Result<()> {
    let remove = format!("\"{}\" /uninstall", uninstaller.display());
    let size_kb = (BROWSER_EXE.len() * 2 + WEBVIEW2_DLL.len() * 2 + APP_ICON.len() * 2) / 1024;
    for (name, value) in [
        ("DisplayName", "Zivar Browser"),
        ("DisplayVersion", VERSION),
        ("Publisher", "Zivar (zivar.my.id)"),
        ("URLInfoAbout", WEBSITE),
        ("HelpLink", WEBSITE),
        ("InstallLocation", &dir.to_string_lossy()),
        ("DisplayIcon", &icon.to_string_lossy()),
        ("UninstallString", &remove),
        ("QuietUninstallString", &format!("{remove} /quiet")),
    ] {
        let value = to_wide(value);
        set_value(name, REG_SZ, value.as_ptr().cast(), value.len() * 2)?;
    }
    for (name, value) in [("EstimatedSize", size_kb as u32), ("NoModify", 1), ("NoRepair", 1)] {
        set_value(name, REG_DWORD, (&raw const value).cast(), 4)?;
    }
    Ok(())
}

fn set_value(name: &str, kind: u32, data: *const core::ffi::c_void, size: usize) -> io::Result<()> {
    let (key, name) = (to_wide(UNINSTALL_KEY), to_wide(name));
    let code = unsafe {
        RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), kind, data, size as u32)
    };
    if code == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(code as i32)) }
}

/// Paths travel as environment variables, so no character in them needs quoting.
fn create_shortcut(link: &Path, target: &Path, icon: &Path) -> bool {
    const SCRIPT: &str = "$ErrorActionPreference = 'Stop'; \
        $s = (New-Object -ComObject WScript.Shell).CreateShortcut($env:ZIVAR_LINK); \
        $s.TargetPath = $env:ZIVAR_TARGET; \
        $s.WorkingDirectory = Split-Path $env:ZIVAR_TARGET; \
        $s.IconLocation = $env:ZIVAR_ICON + ',0'; \
        $s.Description = 'Zivar Browser'; \
        $s.Save()";
    hidden("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .env("ZIVAR_LINK", link)
        .env("ZIVAR_TARGET", target)
        .env("ZIVAR_ICON", icon)
        .status()
        .is_ok_and(|status| status.success())
        && link.exists()
}

/// The desktop can live elsewhere, for example inside OneDrive.
fn known_folder(id: &GUID) -> Option<PathBuf> {
    unsafe {
        let mut path = null_mut();
        let found = SHGetKnownFolderPath(id, 0, null_mut(), &mut path) >= 0;
        let folder = found.then(|| {
            let len = (0..).take_while(|&i| *path.add(i) != 0).count();
            PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(path, len)))
        });
        CoTaskMemFree(path.cast());
        folder
    }
}

pub fn hidden(program: &str) -> Command {
    let mut command = Command::new(program);
    command.creation_flags(CREATE_NO_WINDOW);
    command
}
