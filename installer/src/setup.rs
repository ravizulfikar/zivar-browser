//! Puts Zivar on the computer and takes it off again. Nothing here knows about the window.

use std::ffi::{OsStr, OsString, c_void};
use std::fs;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::null_mut;
use std::thread;
use std::time::Duration;

use windows_sys::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_DWORD, REG_NONE, REG_SZ, RegDeleteKeyValueW, RegDeleteTreeW, RegSetKeyValueW,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};
use windows_sys::Win32::System::Variant::VT_LPWSTR;
use windows_sys::Win32::UI::Shell::PropertiesSystem::{
    GPS_READWRITE, SHGetPropertyStoreFromParsingName,
};
use windows_sys::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Programs, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify, SHGetKnownFolderPath,
};
use windows_sys::Win32::Foundation::{CloseHandle, PROPERTYKEY};
use windows_sys::core::GUID;

use crate::identity;
use crate::text::Text;

pub const WEBSITE: &str = "https://zivar.my.id";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

static BROWSER_EXE: &[u8] = include_bytes!("../../target/release/zivar-browser.exe");
static WEBVIEW2_DLL: &[u8] = include_bytes!("../../target/release/WebView2Loader.dll");
static APP_ICON: &[u8] = include_bytes!("../../assets/icon.ico");

const BROWSER_NAME: &str = "zivar-browser.exe";
const LOADER_NAME: &str = "WebView2Loader.dll";
const UNINSTALLER_NAME: &str = "uninstall.exe";
/// Renamed when the logo changes, because Explorer caches icons by file name.
const ICON_NAME: &str = "icon_v3.ico";
const OLD_ICON_NAME: &str = "icon_v2.ico";
const SHORTCUT_NAME: &str = "Zivar Browser.lnk";
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\ZivarBrowser";
/// What opens links and files with Zivar. The browser knows both names, see `default_browser.rs`.
const CLASS: &str = "ZivarHTML";
const CLASSES_KEY: &str = r"Software\Classes";
const CLIENT_KEY: &str = r"Software\Clients\StartMenuInternet\Zivar Browser";
const REGISTERED_KEY: &str = r"Software\RegisteredApplications";
const PATHS_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\App Paths\zivar-browser.exe";
const APP_NAME: &str = "Zivar Browser";
const SCHEMES: [&str; 2] = ["http", "https"];
const FILE_TYPES: [&str; 8] = [".htm", ".html", ".shtml", ".xht", ".xhtml", ".svg", ".webp", ".pdf"];
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Marks a program file that an update moved aside because Zivar was still using it.
const REPLACED: &str = ".replaced";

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
    let loader = dir.join(LOADER_NAME);
    write_file(&loader, WEBVIEW2_DLL).map_err(|e| cannot_write(&loader, e))?;
    write_file(&icon, APP_ICON).map_err(|e| cannot_write(&icon, e))?;
    let uninstaller = write_uninstaller(&dir).map_err(|(path, e)| cannot_write(&path, e))?;
    // Versions up to 0.3.1 used a script and an older icon.
    let _ = fs::remove_file(dir.join("uninstall.cmd"));
    let _ = fs::remove_file(dir.join(OLD_ICON_NAME));
    remove_replaced(&dir);
    progress(65);

    register(&dir, &uninstaller, &icon).map_err(|e| format!("{}\n{e}", text.cannot_register))?;
    progress(75);

    let all_made = create_shortcuts(&dir, desktop);
    set_app_ids(identity::add(&dir).map_or("", |()| identity::APP_ID), desktop);
    progress(95);
    refresh_icons();
    progress(100);
    Ok(all_made)
}

/// Puts a new version in place while Zivar keeps running. Windows does not let anyone
/// overwrite a running program, but it can be moved aside. `finish_update` does the rest,
/// once Zivar has closed.
pub fn update_running(text: &Text, progress: &dyn Fn(u32)) -> Result<(), String> {
    let dir = install_dir();
    let cannot_write = |path: &Path, e: io::Error| format!("{}\n{}\n{e}", text.cannot_write, path.display());
    fs::create_dir_all(&dir).map_err(|e| cannot_write(&dir, e))?;
    remove_replaced(&dir);
    progress(10);

    let icon = dir.join(ICON_NAME);
    write_file(&icon, APP_ICON).map_err(|e| cannot_write(&icon, e))?;
    let uninstaller = write_uninstaller(&dir).map_err(|(path, e)| cannot_write(&path, e))?;
    progress(40);
    // The browser comes last, so an error before it leaves the old version complete.
    for (name, data, reached) in [(LOADER_NAME, WEBVIEW2_DLL, 60), (BROWSER_NAME, BROWSER_EXE, 90)] {
        let path = dir.join(name);
        replace_in_use(&path, data).map_err(|e| cannot_write(&path, e))?;
        progress(reached);
    }
    register(&dir, &uninstaller, &icon).map_err(|e| format!("{}\n{e}", text.cannot_register))?;
    progress(100);
    Ok(())
}

/// Completes `update_running` after the Zivar with this process ID has closed: the steps that
/// would disturb a running Zivar, and then opening it again if `reopen` is set.
pub fn finish_update(pid: u32, reopen: bool) {
    wait_for_exit(pid);
    let dir = install_dir();
    let browser = dir.join(BROWSER_NAME);
    let desktop = desktop_shortcut_exists();
    // Windows closes a program whose package is replaced. The person may have opened Zivar
    // again by now, and then the package stays as it is until the next update.
    let app_id = (!is_locked(&browser))
        .then(|| identity::add(&dir).map_or("", |()| identity::APP_ID));
    if reopen {
        let _ = Command::new(&browser).arg("--restore-session").current_dir(&dir).spawn();
    }
    create_shortcuts(&dir, desktop);
    if let Some(app_id) = app_id {
        set_app_ids(app_id, desktop);
    }
    let _ = fs::remove_file(dir.join(OLD_ICON_NAME));
    remove_replaced(&dir);
    refresh_icons();
}

/// Also gives up after a while, because a Zivar that hangs must not block the update.
fn wait_for_exit(pid: u32) {
    unsafe {
        let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if !process.is_null() {
            WaitForSingleObject(process, 30_000);
            CloseHandle(process);
        }
    }
}

/// The uninstaller is a copy of this program.
fn write_uninstaller(dir: &Path) -> Result<PathBuf, (PathBuf, io::Error)> {
    let path = dir.join(UNINSTALLER_NAME);
    match std::env::current_exe().and_then(fs::read).and_then(|program| write_file(&path, &program)) {
        Ok(()) => Ok(path),
        Err(e) => Err((path, e)),
    }
}

/// Creates or repairs the shortcuts. Returns whether all of them exist now.
fn create_shortcuts(dir: &Path, desktop: bool) -> bool {
    let (browser, icon) = (dir.join(BROWSER_NAME), dir.join(ICON_NAME));
    let mut all_made = true;
    for folder in shortcut_folders(desktop) {
        all_made &= folder.is_some_and(|f| create_shortcut(&f.join(SHORTCUT_NAME), &browser, &icon));
    }
    all_made
}

fn shortcut_folders(desktop: bool) -> Vec<Option<PathBuf>> {
    let mut folders = vec![known_folder(&FOLDERID_Programs)];
    if desktop {
        folders.push(known_folder(&FOLDERID_Desktop));
    }
    folders
}

fn set_app_ids(app_id: &str, desktop: bool) {
    for folder in shortcut_folders(desktop).into_iter().chain([pinned_folder()]).flatten() {
        set_shortcut_app_id(&folder.join(SHORTCUT_NAME), app_id);
    }
}

/// Makes Explorer pick up a changed icon.
fn refresh_icons() {
    let _ = hidden("ie4uinit.exe").arg("-show").status();
}

/// Like `write_file`, but also works while the old file is running.
fn replace_in_use(path: &Path, data: &[u8]) -> io::Result<()> {
    if !is_locked(path) {
        return write_file(path, data);
    }
    let with = |suffix: &str| {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        PathBuf::from(name)
    };
    let new = with(".new");
    // A file of an earlier update can still be in use, for example by an AI agent.
    let aside = (0..100)
        .map(|n| with(&format!("{REPLACED}{n}")))
        .find(|p| !p.exists())
        .ok_or(io::ErrorKind::AlreadyExists)?;
    let result = fs::write(&new, data).and_then(|()| fs::rename(path, &aside)).and_then(|()| {
        retry(|| fs::rename(&new, path)).inspect_err(|_| {
            let _ = fs::rename(&aside, path);
        })
    });
    if result.is_err() {
        let _ = fs::remove_file(&new);
    }
    result
}

/// Deletes the files that `replace_in_use` moved aside, except those still in use.
fn remove_replaced(dir: &Path) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().contains(REPLACED) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Removes the program but not the person's data. Only files that the installer wrote are
/// deleted; the uninstaller itself is left for `remove_self`.
pub fn uninstall(text: &Text, progress: &dyn Fn(u32)) -> Result<(), String> {
    let dir = install_dir();
    close_browser(&dir.join(BROWSER_NAME));
    identity::remove(&dir);
    progress(30);

    for name in [BROWSER_NAME, LOADER_NAME, ICON_NAME, OLD_ICON_NAME, "uninstall.cmd"] {
        let path = dir.join(name);
        retry(|| match fs::remove_file(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        })
        .map_err(|e| format!("{}\n{}\n{e}", text.cannot_remove, path.display()))?;
    }
    remove_replaced(&dir);
    progress(70);

    for folder in [known_folder(&FOLDERID_Programs), known_folder(&FOLDERID_Desktop)] {
        if let Some(folder) = folder {
            let _ = fs::remove_file(folder.join(SHORTCUT_NAME));
        }
    }
    unregister_browser();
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
        set_text(UNINSTALL_KEY, name, value)?;
    }
    for (name, value) in [("EstimatedSize", size_kb as u32), ("NoModify", 1), ("NoRepair", 1)] {
        set_value(UNINSTALL_KEY, name, REG_DWORD, (&raw const value).cast(), 4)?;
    }
    register_browser(&dir.join(BROWSER_NAME), icon)
}

/// Lets the person choose Zivar as the default browser in the settings of Windows. An installer
/// cannot make that choice.
fn register_browser(browser: &Path, icon: &Path) -> io::Result<()> {
    let start = format!("\"{}\"", browser.display());
    // The browser takes nothing after `--open` as an option, whatever a link contains.
    let open = format!("{start} --open \"%1\"");
    let icon = format!("{},0", icon.display());

    let class = format!(r"{CLASSES_KEY}\{CLASS}");
    set_text(&class, "", "Zivar Browser Document")?;
    set_text(&class, "URL Protocol", "")?;
    set_text(&format!(r"{class}\DefaultIcon"), "", &icon)?;
    set_text(&format!(r"{class}\shell\open\command"), "", &open)?;
    let application = format!(r"{class}\Application");
    let capabilities = format!(r"{CLIENT_KEY}\Capabilities");
    for key in [&application, &capabilities] {
        set_text(key, "ApplicationName", APP_NAME)?;
        set_text(key, "ApplicationDescription", "A light browser that keeps your data on this computer.")?;
        set_text(key, "ApplicationIcon", &icon)?;
    }
    set_text(&application, "ApplicationCompany", "Zivar (zivar.my.id)")?;

    set_text(CLIENT_KEY, "", APP_NAME)?;
    set_text(&format!(r"{CLIENT_KEY}\DefaultIcon"), "", &icon)?;
    set_text(&format!(r"{CLIENT_KEY}\shell\open\command"), "", &start)?;
    set_text(&format!(r"{capabilities}\StartMenu"), "StartMenuInternet", APP_NAME)?;
    for scheme in SCHEMES {
        set_text(&format!(r"{capabilities}\URLAssociations"), scheme, CLASS)?;
    }
    for file_type in FILE_TYPES {
        set_text(&format!(r"{capabilities}\FileAssociations"), file_type, CLASS)?;
        // Puts Zivar into the "Open with" menu.
        set_value(&open_with_key(file_type), CLASS, REG_NONE, null_mut(), 0)?;
    }
    // Without these, Windows can download a page first and give Zivar the file instead of the link.
    let takes_links = 1u32;
    set_text(PATHS_KEY, "", &browser.to_string_lossy())?;
    set_text(PATHS_KEY, "SupportedProtocols", "http:https:file")?;
    set_value(PATHS_KEY, "UseUrl", REG_DWORD, (&raw const takes_links).cast(), 4)?;
    set_text(REGISTERED_KEY, APP_NAME, &capabilities)?;
    tell_associations_changed();
    Ok(())
}

/// Windows asks for another browser the next time if Zivar was the default one.
fn unregister_browser() {
    let remove_value = |key: &str, name: &str| unsafe {
        RegDeleteKeyValueW(HKEY_CURRENT_USER, to_wide(key).as_ptr(), to_wide(name).as_ptr());
    };
    remove_value(REGISTERED_KEY, APP_NAME);
    for file_type in FILE_TYPES {
        remove_value(&open_with_key(file_type), CLASS);
    }
    for key in [CLIENT_KEY, PATHS_KEY, &format!(r"{CLASSES_KEY}\{CLASS}")] {
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, to_wide(key).as_ptr()) };
    }
    tell_associations_changed();
}

fn open_with_key(file_type: &str) -> String {
    format!(r"{CLASSES_KEY}\{file_type}\OpenWithProgids")
}

fn tell_associations_changed() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, null_mut(), null_mut()) };
}

/// An empty name stands for the default value of the key.
fn set_text(key: &str, name: &str, value: &str) -> io::Result<()> {
    let value = to_wide(value);
    set_value(key, name, REG_SZ, value.as_ptr().cast(), value.len() * 2)
}

fn set_value(key: &str, name: &str, kind: u32, data: *const c_void, size: usize) -> io::Result<()> {
    let (key, name) = (to_wide(key), to_wide(name));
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

/// Where Windows keeps the shortcuts that the person pinned to the taskbar.
fn pinned_folder() -> Option<PathBuf> {
    let appdata = PathBuf::from(std::env::var_os("APPDATA")?);
    Some(appdata.join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"))
}

/// The taskbar puts a window on its pinned button only if both have the same app ID, and the
/// package changes the ID of the window. An empty ID stands for the path of the program.
fn set_shortcut_app_id(link: &Path, app_id: &str) -> bool {
    /// The start of the function table that every `IPropertyStore` has.
    #[repr(C)]
    struct PropertyStoreVtbl {
        query_interface: usize,
        add_ref: usize,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        get_count: usize,
        get_at: usize,
        get_value: usize,
        set_value:
            unsafe extern "system" fn(*mut c_void, *const PROPERTYKEY, *const PROPVARIANT) -> i32,
        commit: unsafe extern "system" fn(*mut c_void) -> i32,
    }
    const PKEY_APP_USER_MODEL_ID: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
        pid: 5,
    };
    const IID_IPROPERTYSTORE: GUID = GUID::from_u128(0x886d8eeb_8cf2_4446_8d02_cdba1dbdcf99);

    if !link.exists() {
        return false;
    }
    let mut id = to_wide(app_id);
    unsafe {
        let ready = CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED as u32) >= 0;
        let mut store: *mut c_void = null_mut();
        let opened = SHGetPropertyStoreFromParsingName(
            to_wide(link).as_ptr(),
            null_mut(),
            GPS_READWRITE,
            &IID_IPROPERTYSTORE,
            &mut store,
        ) >= 0;
        let mut saved = false;
        if opened && !store.is_null() {
            let vtbl = &**store.cast::<*const PropertyStoreVtbl>();
            // An empty value removes the ID.
            let mut value: PROPVARIANT = std::mem::zeroed();
            if !app_id.is_empty() {
                value.Anonymous.Anonymous.vt = VT_LPWSTR;
                value.Anonymous.Anonymous.Anonymous.pwszVal = id.as_mut_ptr();
            }
            saved = (vtbl.set_value)(store, &PKEY_APP_USER_MODEL_ID, &value) >= 0
                && (vtbl.commit)(store) >= 0;
            (vtbl.release)(store);
        }
        if ready {
            CoUninitialize();
        }
        saved
    }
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
