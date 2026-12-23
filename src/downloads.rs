//! Where downloads are saved, and the events that report their progress.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub enum DownloadEvent {
    Started {
        id: u32,
        tab_id: u32,
        filename: String,
        url: String,
        path: String,
        /// `None` when the server does not say how large the file is.
        total: Option<u64>,
    },
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    Progress { id: u32, received: u64 },
    /// The file can harm the computer, so the download waits for `answer`.
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    NeedsConfirm { id: u32 },
    Finished { id: u32, state: &'static str },
}

pub const ACTIVE: &str = "active";
pub const DONE: &str = "done";
pub const FAILED: &str = "failed";
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub const CANCELED: &str = "canceled";

/// Kinds of files that can run a program or change the system once they are opened.
#[cfg(any(target_os = "windows", test))]
fn can_harm(path: &Path) -> bool {
    const EXTENSIONS: &[&str] = &[
        "accda", "accdb", "accde", "ade", "adp", "appcontent-ms", "appinstaller", "application",
        "appref-ms", "appx", "appxbundle", "asp", "aspx", "bas", "bat", "cab", "cer", "chm", "cmd",
        "cnt", "com", "cpl", "crt", "dll", "diagcab", "drv", "exe", "fon", "gadget", "grp", "hlp",
        "hpj", "hta", "img", "inf", "ins", "iso", "isp", "jar", "jnlp", "job", "js", "jse",
        "library-ms", "lnk", "local", "mad", "maf", "mag", "mam", "manifest", "maq", "mar", "mas",
        "mat", "mau", "mav", "maw", "mda", "mdb", "mde", "mdt", "mdw", "mdz", "msc", "msh", "msh1",
        "msh1xml", "msh2", "msh2xml", "mshxml", "msi", "msix", "msixbundle", "msp", "mst", "ocx",
        "ops", "pcd", "pif", "plg", "prf", "prg", "ps1", "ps1xml", "ps2", "ps2xml", "psc1", "psc2",
        "pst", "py", "pyc", "pyw", "rb", "reg", "scf", "scr", "sct", "search-ms", "settingcontent-ms",
        "shb", "shs", "slk", "sys", "theme", "themepack", "url", "vb", "vbe", "vbs", "vhd", "vhdx",
        "vsmacros", "vsw", "website", "ws", "wsc", "wsf", "wsh", "xbap", "xll", "xrm-ms",
    ];
    let Some(extension) = path.extension() else { return false };
    let extension = extension.to_string_lossy().to_ascii_lowercase();
    EXTENSIONS.contains(&extension.as_str())
}

/// Picks a path in `dir` that neither an existing file nor a running download uses, by adding
/// " (1)", " (2)" and so on before the extension.
pub fn unique_path(dir: &Path, filename: &str, reserved: &HashSet<PathBuf>) -> PathBuf {
    let filename = if filename.is_empty() { "download" } else { filename };
    let is_free = |path: &PathBuf| !reserved.contains(path) && path.symlink_metadata().is_err();
    let first = dir.join(filename);
    if is_free(&first) {
        return first;
    }
    let (stem, ext) = split_extension(filename);
    (1u32..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(is_free)
        .expect("some number is free")
}

/// Splits off the extension with its dot, and keeps double ones such as `.tar.gz` whole.
fn split_extension(filename: &str) -> (&str, &str) {
    let Some(dot) = filename.rfind('.').filter(|&i| i > 0) else {
        return (filename, "");
    };
    let stem = &filename[..dot];
    let dot = match stem.rfind('.') {
        Some(i) if i > 0 && stem[i..].eq_ignore_ascii_case(".tar") => i,
        _ => dot,
    };
    filename.split_at(dot)
}

/// Opens a finished download with the program the system uses for that kind of file.
pub fn open_file(path: &str) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        use windows::core::{HSTRING, w};
        let result = unsafe {
            ShellExecuteW(None, w!("open"), &HSTRING::from(path), None, None, SW_SHOWNORMAL)
        };
        // Values up to 32 are error codes.
        if result.0 as usize > 32 {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    }
    #[cfg(target_os = "macos")]
    return std::process::Command::new("open").arg(path).spawn().map(drop);
    #[cfg(target_os = "linux")]
    return std::process::Command::new("xdg-open").arg(path).spawn().map(drop);
}

/// Opens the folder that holds a download, with the file selected where the system can do that.
pub fn show_in_folder(path: &str) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        // Explorer reads its own command line, so the quotes must go exactly here.
        std::process::Command::new("explorer.exe")
            .raw_arg(format!("/select,\"{path}\""))
            .spawn()
            .map(drop)
    }
    #[cfg(target_os = "macos")]
    return std::process::Command::new("open").args(["-R", path]).spawn().map(drop);
    #[cfg(target_os = "linux")]
    return std::process::Command::new("xdg-open")
        .arg(Path::new(path).parent().unwrap_or(Path::new("/")))
        .spawn()
        .map(drop);
}

/// Asks for a folder with the system's own dialog. `None` when the person cancels.
#[cfg(target_os = "windows")]
pub fn pick_folder(owner: isize) -> Option<String> {
    use webview2_com::take_pwstr;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::UI::Shell::{
        FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
    };
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        dialog.SetOptions(FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        dialog.Show(Some(HWND(owner as _))).ok()?;
        let path = dialog.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        Some(take_pwstr(path))
    }
}

#[cfg(target_os = "windows")]
pub use tracker::{answer, attach, cancel};

/// Follows each download through WebView2, which wry only reports at the start and the end.
#[cfg(target_os = "windows")]
mod tracker {
    use super::*;
    use crate::{UserEvent, storage};
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::{Duration, Instant};
    use tao::event_loop::EventLoopProxy;
    use webview2_com::Microsoft::Web::WebView2::Win32::*;
    use webview2_com::{
        BytesReceivedChangedEventHandler, DownloadStartingEventHandler,
        SaveFileSecurityCheckStartingEventHandler, StateChangedEventHandler, take_pwstr,
    };
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor};
    use windows::core::{HSTRING, Interface, PWSTR};
    use wry::{WebView, WebViewExtWindows};

    const PROGRESS_INTERVAL: Duration = Duration::from_millis(400);

    thread_local! {
        /// Running downloads and the paths they will be saved to.
        static RUNNING: RefCell<HashMap<u32, (ICoreWebView2DownloadOperation, PathBuf)>> =
            RefCell::new(HashMap::new());
        /// Downloads that wait for the person to keep or discard them.
        static WAITING: RefCell<HashMap<u32, Waiting>> = RefCell::new(HashMap::new());
    }

    type Waiting = (ICoreWebView2SaveFileSecurityCheckStartingEventArgs, ICoreWebView2Deferral);

    /// Keeps or discards a download that waits for the person.
    pub fn answer(id: u32, keep: bool) {
        let Some((args, deferral)) = WAITING.with_borrow_mut(|waiting| waiting.remove(&id)) else {
            return;
        };
        let _ = unsafe {
            if keep { args.SetSuppressDefaultPolicy(true) } else { args.SetCancelSave(true) }
        };
        let _ = unsafe { deferral.Complete() };
        if !keep {
            cancel(id);
        }
    }

    pub fn cancel(id: u32) {
        if WAITING.with_borrow(|waiting| waiting.contains_key(&id)) {
            return answer(id, false);
        }
        // Cancelling reports the new state at once, so the map must not stay borrowed.
        let operation = RUNNING.with_borrow(|running| running.get(&id).map(|(op, _)| op.clone()));
        if let Some(operation) = operation {
            let _ = unsafe { operation.Cancel() };
        }
    }

    pub fn attach(
        webview: &WebView,
        tab_id: u32,
        proxy: &EventLoopProxy<UserEvent>,
        next_id: &Arc<AtomicU32>,
        may_be_only_download: bool,
    ) {
        let Ok(core) = webview.webview().cast::<ICoreWebView2_4>() else { return };
        let proxy = proxy.clone();
        let check_proxy = proxy.clone();
        let next_id = Arc::clone(next_id);
        let controller = webview.controller();
        let handler = DownloadStartingEventHandler::create(Box::new(move |core, args| {
            let (Some(core), Some(args)) = (core, args) else { return Ok(()) };
            if may_be_only_download {
                let _ = unsafe { outlive_empty_tab(&core, &controller) };
            }
            unsafe { start(&args, tab_id, &proxy, next_id.fetch_add(1, Ordering::Relaxed)) }
        }));
        let _ = unsafe { core.add_DownloadStarting(&handler, &mut 0) };

        // For files such as programs WebView2 waits for an answer in its own popup, which `start`
        // hides. Without an answer the download never finishes, so Zivar has to ask instead.
        if let Ok(core) = core.cast::<ICoreWebView2_26>() {
            let handler = SaveFileSecurityCheckStartingEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                unsafe { check(&args, &check_proxy) }
            }));
            let _ = unsafe { core.add_SaveFileSecurityCheckStarting(&handler, &mut 0) };
        }
    }

    unsafe fn check(
        args: &ICoreWebView2SaveFileSecurityCheckStartingEventArgs,
        proxy: &EventLoopProxy<UserEvent>,
    ) -> windows::core::Result<()> {
        unsafe {
            let mut path = PWSTR::null();
            args.FilePath(&mut path)?;
            let path = PathBuf::from(take_pwstr(path));
            let id = RUNNING.with_borrow(|running| {
                running.iter().find(|(_, (_, p))| *p == path).map(|(&id, _)| id)
            });
            // Files that a page saves in another way keep WebView2's own check.
            let Some(id) = id else { return Ok(()) };
            if !can_harm(&path) {
                return args.SetSuppressDefaultPolicy(true);
            }
            let deferral = args.GetDeferral()?;
            WAITING.with_borrow_mut(|waiting| waiting.insert(id, (args.clone(), deferral)));
            let _ = proxy.send_event(UserEvent::Download(DownloadEvent::NeedsConfirm { id }));
            Ok(())
        }
    }

    /// A tab opened only for this download asks to be closed at once, and wry then destroys the
    /// tab's window. Moving WebView2 to the main window first keeps the download reporting.
    unsafe fn outlive_empty_tab(
        core: &ICoreWebView2,
        controller: &ICoreWebView2Controller,
    ) -> windows::core::Result<()> {
        unsafe {
            let mut page = PWSTR::null();
            core.Source(&mut page)?;
            if !matches!(take_pwstr(page).as_str(), "" | "about:blank") {
                return Ok(());
            }
            let mut tab_window = HWND::default();
            controller.ParentWindow(&mut tab_window)?;
            controller.SetIsVisible(false)?;
            controller.SetParentWindow(GetAncestor(tab_window, GA_ROOT))
        }
    }

    unsafe fn start(
        args: &ICoreWebView2DownloadStartingEventArgs,
        tab_id: u32,
        proxy: &EventLoopProxy<UserEvent>,
        id: u32,
    ) -> windows::core::Result<()> {
        unsafe {
            let operation = args.DownloadOperation()?;
            let mut url = PWSTR::null();
            operation.Uri(&mut url)?;
            let mut suggested = PWSTR::null();
            args.ResultFilePath(&mut suggested)?;
            let suggested = PathBuf::from(take_pwstr(suggested));
            let name = suggested.file_name().unwrap_or_default().to_string_lossy();
            let mut total = 0i64;
            operation.TotalBytesToReceive(&mut total)?;

            let path = RUNNING.with_borrow_mut(|running| {
                let reserved = running.values().map(|(_, path)| path.clone()).collect();
                let path = unique_path(&storage::downloads_dir(), &name, &reserved);
                running.insert(id, (operation.clone(), path.clone()));
                path
            });
            args.SetResultFilePath(&HSTRING::from(path.as_path()))?;
            // Zivar lists downloads itself, so WebView2 must not open its own popup.
            args.SetHandled(true)?;

            let _ = proxy.send_event(UserEvent::Download(DownloadEvent::Started {
                id,
                tab_id,
                filename: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                url: take_pwstr(url),
                path: path.to_string_lossy().into_owned(),
                total: u64::try_from(total).ok().filter(|&t| t > 0),
            }));

            let progress_proxy = proxy.clone();
            let last_report = Cell::new(Instant::now());
            operation.add_BytesReceivedChanged(
                &BytesReceivedChangedEventHandler::create(Box::new(move |operation, _| {
                    let Some(operation) = operation else { return Ok(()) };
                    if last_report.get().elapsed() < PROGRESS_INTERVAL {
                        return Ok(());
                    }
                    last_report.set(Instant::now());
                    let mut received = 0i64;
                    operation.BytesReceived(&mut received)?;
                    let _ = progress_proxy.send_event(UserEvent::Download(
                        DownloadEvent::Progress { id, received: received.max(0) as u64 },
                    ));
                    Ok(())
                })),
                &mut 0,
            )?;

            let state_proxy = proxy.clone();
            operation.add_StateChanged(
                &StateChangedEventHandler::create(Box::new(move |operation, _| {
                    let Some(operation) = operation else { return Ok(()) };
                    let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
                    operation.State(&mut state)?;
                    let state = match state {
                        COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS => return Ok(()),
                        COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED => DONE,
                        _ => {
                            let mut reason = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON::default();
                            operation.InterruptReason(&mut reason)?;
                            if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED {
                                CANCELED
                            } else {
                                FAILED
                            }
                        }
                    };
                    RUNNING.with_borrow_mut(|running| running.remove(&id));
                    // The connection can fail before the person answers.
                    WAITING.with_borrow_mut(|waiting| waiting.remove(&id));
                    let _ = state_proxy
                        .send_event(UserEvent::Download(DownloadEvent::Finished { id, state }));
                    Ok(())
                })),
                &mut 0,
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zivar-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn existing_files_are_never_reused() {
        let dir = temp_dir("existing");
        let none = HashSet::new();
        assert_eq!(unique_path(&dir, "laporan.txt", &none), dir.join("laporan.txt"));
        std::fs::write(dir.join("laporan.txt"), "SATU").unwrap();
        assert_eq!(unique_path(&dir, "laporan.txt", &none), dir.join("laporan (1).txt"));
        std::fs::write(dir.join("laporan (1).txt"), "DUA").unwrap();
        assert_eq!(unique_path(&dir, "laporan.txt", &none), dir.join("laporan (2).txt"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn running_downloads_keep_their_name() {
        let dir = temp_dir("running");
        let reserved = HashSet::from([dir.join("foto.jpg")]);
        assert_eq!(unique_path(&dir, "foto.jpg", &reserved), dir.join("foto (1).jpg"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn programs_need_an_answer() {
        for name in ["arke-setup.exe", "SETUP.MSI", "skrip.ps1"] {
            assert!(can_harm(Path::new(name)), "{name}");
        }
        for name in ["laporan.exe.pdf", "exe", "foto.jpg", "arsip.zip"] {
            assert!(!can_harm(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn number_goes_before_the_extension() {
        assert_eq!(split_extension("a.tar.gz"), ("a", ".tar.gz"));
        assert_eq!(split_extension("v1.2.zip"), ("v1.2", ".zip"));
        assert_eq!(split_extension("README"), ("README", ""));
        assert_eq!(split_extension(".env"), (".env", ""));
        assert_eq!(split_extension(".tar.gz"), (".tar", ".gz"));
    }
}
