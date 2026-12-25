//! Where downloads are saved, and the events that report their progress.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::download_engine::{Found, Login};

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
    /// A website started a download that Zivar's own engine may take over. WebView2 waits until
    /// `decide` tells which of the two gets it.
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    Offered(Box<Offer>),
    /// What the server told the engine about it.
    LookedUp(Box<Offer>, Result<Found, String>),
    /// The sign-ins that a page asked for with `read_logins`.
    LoggedIn(Wish, Vec<Login>),
}

#[derive(Debug)]
pub struct Offer {
    pub id: u32,
    pub tab_id: u32,
    pub filename: String,
    pub url: String,
    pub page: String,
    /// Zero when the server does not say.
    pub total: u64,
    pub login: Login,
    /// Whose sign-ins it uses and whether it is incognito, when no tab can tell.
    pub owner: Option<(Option<String>, bool)>,
    /// Nobody clicked it, so it waits for an answer whatever the settings say.
    pub must_ask: bool,
}

/// What the person wants to do as soon as the sign-ins are known.
#[derive(Debug)]
pub enum Wish {
    /// Downloads from these addresses, each with the page that has the link, now or once the
    /// person resumes them.
    Add { links: Vec<(String, String)>, jar: Option<String>, incognito: bool, now: bool },
    Resume(u32),
    ChangeAddress(u32, String),
    /// Finds out how to save the video with this question.
    Video(u32),
    /// The same for a video that is a plain file.
    VideoFile(u32),
    /// Finds out which videos the playlist in this question has.
    Playlist(u32),
    /// Offers to download a link that the person copied.
    Copied { url: String, jar: Option<String> },
    /// Looks for files on a website, see `grabber`.
    Grab(u32, crate::grabber::Order),
}

pub const ACTIVE: &str = "active";
/// Waits for its turn, for the person to go on, or for the person to say whether it may start.
pub const QUEUED: &str = "queued";
pub const PAUSED: &str = "paused";
pub const ASKING: &str = "asking";
pub const DONE: &str = "done";
pub const FAILED: &str = "failed";
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub const CANCELED: &str = "canceled";

/// Whether a download in this state can still become a file without being started anew.
pub fn is_unfinished(state: &str) -> bool {
    matches!(state, ACTIVE | QUEUED | PAUSED | ASKING)
}

/// The unfinished file that Zivar's own engine writes beside the final one.
pub fn part_path(path: &Path) -> PathBuf {
    let mut path = path.as_os_str().to_os_string();
    path.push(".zvpart");
    path.into()
}

/// Kinds of files that can run a program or change the system once they are opened.
pub fn can_harm(path: &Path) -> bool {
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
    let is_free = |path: &PathBuf| {
        !reserved.contains(path) && path.symlink_metadata().is_err() && part_path(path).symlink_metadata().is_err()
    };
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

/// Paths of downloads that are not over, by WebView2 as well as by Zivar's own engine.
static CLAIMED: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);

fn claimed<T>(change: impl FnOnce(&mut HashSet<PathBuf>) -> T) -> T {
    let mut claimed = CLAIMED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    change(claimed.get_or_insert_default())
}

/// Picks a free path as `unique_path` does, and keeps it from other downloads until `release`.
pub fn claim(dir: &Path, filename: &str) -> PathBuf {
    claimed(|claimed| {
        let path = unique_path(dir, filename, claimed);
        claimed.insert(path.clone());
        path
    })
}

/// Keeps a path that was picked before Zivar was closed.
pub fn claim_again(path: &Path) {
    claimed(|claimed| claimed.insert(path.to_path_buf()));
}

pub fn release(path: &Path) {
    claimed(|claimed| claimed.remove(path));
}

/// Takes back the number that WebView2 puts behind a name when its own folder already has such a
/// file. Zivar may save elsewhere, and counts itself.
#[cfg(any(target_os = "windows", test))]
fn without_number(suggested: &str, real: &str) -> String {
    let ((stem, ext), (real_stem, real_ext)) = (split_extension(suggested), split_extension(real));
    let number = stem.strip_prefix(real_stem).and_then(|rest| rest.strip_prefix(" (")?.strip_suffix(')'));
    let is_numbered = number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    if is_numbered && ext == real_ext { real } else { suggested }.to_string()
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

/// Asks for a folder or a file with the system's own dialog. `None` when the person cancels.
#[cfg(target_os = "windows")]
pub fn pick_path(owner: isize, folder: bool) -> Option<String> {
    use webview2_com::take_pwstr;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::UI::Shell::{
        FILEOPENDIALOGOPTIONS, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
    };
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let kind = if folder { FOS_PICKFOLDERS } else { FILEOPENDIALOGOPTIONS::default() };
        dialog.SetOptions(kind | FOS_FORCEFILESYSTEM).ok()?;
        dialog.Show(Some(HWND(owner as _))).ok()?;
        let path = dialog.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        Some(take_pwstr(path))
    }
}

#[cfg(target_os = "windows")]
pub use tracker::{answer, attach, cancel, decide, is_offering, read_logins};

/// Follows each download through WebView2, which wry only reports at the start and the end.
#[cfg(target_os = "windows")]
mod tracker {
    use super::*;
    use crate::{UserEvent, download_rules, storage};
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::{Duration, Instant};
    use tao::event_loop::EventLoopProxy;
    use webview2_com::Microsoft::Web::WebView2::Win32::*;
    use webview2_com::{
        BytesReceivedChangedEventHandler, DownloadStartingEventHandler, GetCookiesCompletedHandler,
        SaveFileSecurityCheckStartingEventHandler, StateChangedEventHandler, take_pwstr,
    };
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor};
    use windows::core::{HSTRING, Interface, PWSTR};
    use wry::{WebView, WebViewExtWindows};

    const PROGRESS_INTERVAL: Duration = Duration::from_millis(400);

    struct Running {
        operation: ICoreWebView2DownloadOperation,
        /// Whether `operation` has reported any progress yet.
        progressed: Rc<Cell<bool>>,
        /// Operations that lost their connection. WebView2 stops reporting on the current one
        /// when these are released.
        replaced: Vec<ICoreWebView2DownloadOperation>,
        /// Where the download will be saved.
        path: PathBuf,
        tab_id: u32,
        /// The person chose to keep a file that can harm the computer.
        keep: bool,
    }

    thread_local! {
        static RUNNING: RefCell<HashMap<u32, Running>> = RefCell::new(HashMap::new());
        /// Downloads that wait for the person to keep or discard them.
        static WAITING: RefCell<HashMap<u32, Waiting>> = RefCell::new(HashMap::new());
        /// Downloads that the engine may take over.
        static OFFERED: RefCell<HashMap<u32, Offered>> = RefCell::new(HashMap::new());
    }

    struct Offered {
        args: ICoreWebView2DownloadStartingEventArgs,
        deferral: ICoreWebView2Deferral,
        tab_id: u32,
        proxy: EventLoopProxy<UserEvent>,
    }

    /// Whether a download of this tab still waits for `decide`, which needs the tab.
    pub fn is_offering(tab_id: u32) -> bool {
        OFFERED.with_borrow(|offered| offered.values().any(|offer| offer.tab_id == tab_id))
    }

    /// Ends the wait of an offered download. WebView2 drops it when the engine takes it over.
    pub fn decide(id: u32, take_over: bool) {
        let Some(offer) = OFFERED.with_borrow_mut(|offered| offered.remove(&id)) else { return };
        unsafe {
            let _ = if take_over { offer.args.SetCancel(true) } else { start(&offer.args, offer.tab_id, &offer.proxy, id) };
            let _ = offer.deferral.Complete();
        }
    }

    /// Finds out what websites need to recognize the person, with the sign-ins of this webview.
    /// `done` gets one answer for each address, in the same order.
    pub fn read_logins(webview: &WebView, urls: &[String], done: impl FnOnce(Vec<Login>) + 'static) {
        read_logins_of(&webview.webview(), urls, done);
    }

    fn read_logins_of(core: &ICoreWebView2, urls: &[String], done: impl FnOnce(Vec<Login>) + 'static) {
        struct Reading<F> {
            logins: Vec<Login>,
            missing: usize,
            done: Option<F>,
        }
        let login = Login { cookies: String::new(), user_agent: unsafe { user_agent(core) }.unwrap_or_default() };
        let reading = Reading { logins: vec![login; urls.len()], missing: urls.len(), done: Some(done) };
        let reading = Rc::new(RefCell::new(reading));
        let answer = move |at: usize, cookies: String| {
            let mut state = reading.borrow_mut();
            state.logins[at].cookies = cookies;
            state.missing -= 1;
            let done = (state.missing == 0).then(|| state.done.take()).flatten();
            let logins = if done.is_some() { std::mem::take(&mut state.logins) } else { Vec::new() };
            drop(state);
            if let Some(done) = done {
                done(logins);
            }
        };
        let manager = core.cast::<ICoreWebView2_2>().and_then(|core| unsafe { core.CookieManager() });
        for (at, url) in urls.iter().enumerate() {
            let reply = answer.clone();
            let handler = GetCookiesCompletedHandler::create(Box::new(move |result, list| {
                let cookies = result.ok().and(list).and_then(|list| unsafe { cookie_header(&list) }.ok());
                reply(at, cookies.unwrap_or_default());
                Ok(())
            }));
            let is_asked = manager.as_ref().is_ok_and(|manager| {
                unsafe { manager.GetCookies(&HSTRING::from(url.as_str()), &handler) }.is_ok()
            });
            if !is_asked {
                answer(at, String::new());
            }
        }
    }

    unsafe fn user_agent(core: &ICoreWebView2) -> windows::core::Result<String> {
        let mut agent = PWSTR::null();
        unsafe { core.Settings()?.cast::<ICoreWebView2Settings2>()?.UserAgent(&mut agent)? };
        Ok(take_pwstr(agent))
    }

    unsafe fn cookie_header(list: &ICoreWebView2CookieList) -> windows::core::Result<String> {
        unsafe {
            let mut count = 0;
            list.Count(&mut count)?;
            let mut pairs = Vec::new();
            for index in 0..count {
                let cookie = list.GetValueAtIndex(index)?;
                let (mut name, mut value) = (PWSTR::null(), PWSTR::null());
                cookie.Name(&mut name)?;
                cookie.Value(&mut value)?;
                pairs.push(format!("{}={}", take_pwstr(name), take_pwstr(value)));
            }
            Ok(pairs.join("; "))
        }
    }

    /// Offers a new download to the engine when the settings ask for that. Tells whether WebView2
    /// has to wait now.
    unsafe fn offer(
        core: &ICoreWebView2,
        args: &ICoreWebView2DownloadStartingEventArgs,
        tab_id: u32,
        proxy: &EventLoopProxy<UserEvent>,
        id: u32,
    ) -> windows::core::Result<bool> {
        unsafe {
            let operation = args.DownloadOperation()?;
            let mut total = 0i64;
            operation.TotalBytesToReceive(&mut total)?;
            let filename = file_name(args, &operation)?;
            let url = uri(&operation)?;
            // Without a size there is no telling whether the engine would get the same file.
            if total <= 0 || !download_rules::in_use().wants(&url, &filename) || was_interrupted(&operation)? {
                return Ok(false);
            }
            let mut page = PWSTR::null();
            core.Source(&mut page)?;
            let page = take_pwstr(page);
            let deferral = args.GetDeferral()?;
            let offered = Offered { args: args.clone(), deferral, tab_id, proxy: proxy.clone() };
            OFFERED.with_borrow_mut(|all| all.insert(id, offered));
            let proxy = proxy.clone();
            read_logins_of(core, &[url.clone()], move |mut logins| {
                let login = logins.pop().unwrap_or_default();
                let offer = Offer { id, tab_id, filename, url, page, total: total as u64, login, owner: None, must_ask: false };
                let _ = proxy.send_event(UserEvent::Download(DownloadEvent::Offered(Box::new(offer))));
            });
            Ok(true)
        }
    }

    type Waiting = (ICoreWebView2SaveFileSecurityCheckStartingEventArgs, ICoreWebView2Deferral);

    /// Keeps or discards a download that waits for the person.
    pub fn answer(id: u32, keep: bool) {
        if keep {
            RUNNING.with_borrow_mut(|running| {
                if let Some(download) = running.get_mut(&id) {
                    download.keep = true;
                }
            });
        }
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
        let operation = RUNNING.with_borrow(|running| running.get(&id).map(|d| d.operation.clone()));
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
            let id = next_id.fetch_add(1, Ordering::Relaxed);
            unsafe {
                if offer(&core, &args, tab_id, &proxy, id).unwrap_or(false) {
                    return Ok(());
                }
                start(&args, tab_id, &proxy, id)
            }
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
            let download = RUNNING.with_borrow(|running| {
                running.iter().find(|(_, d)| d.path == path).map(|(&id, d)| (id, d.keep))
            });
            // Files that a page saves in another way keep WebView2's own check.
            let Some((id, keep)) = download else { return Ok(()) };
            if keep || !can_harm(&path) {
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

    unsafe fn uri(operation: &ICoreWebView2DownloadOperation) -> windows::core::Result<String> {
        let mut uri = PWSTR::null();
        unsafe { operation.Uri(&mut uri)? };
        Ok(take_pwstr(uri))
    }

    /// The name that WebView2 suggests for a file, without a number of its own.
    unsafe fn file_name(
        args: &ICoreWebView2DownloadStartingEventArgs,
        operation: &ICoreWebView2DownloadOperation,
    ) -> windows::core::Result<String> {
        unsafe {
            let (mut suggested, mut header) = (PWSTR::null(), PWSTR::null());
            args.ResultFilePath(&mut suggested)?;
            operation.ContentDisposition(&mut header)?;
            let suggested = PathBuf::from(take_pwstr(suggested));
            let suggested = suggested.file_name().unwrap_or_default().to_string_lossy();
            let real = download_rules::name_from_header(&take_pwstr(header));
            Ok(without_number(&suggested, &real.unwrap_or(download_rules::name_from_url(&uri(operation)?))))
        }
    }

    unsafe fn received(operation: &ICoreWebView2DownloadOperation) -> windows::core::Result<i64> {
        let mut received = 0i64;
        unsafe { operation.BytesReceived(&mut received)? };
        Ok(received)
    }

    /// Whether the connection dropped at least once. A canceled download does not count.
    unsafe fn was_interrupted(
        operation: &ICoreWebView2DownloadOperation,
    ) -> windows::core::Result<bool> {
        let mut reason = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON::default();
        unsafe { operation.InterruptReason(&mut reason)? };
        Ok(reason != COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NONE
            && reason != COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED)
    }

    /// When a connection drops, WebView2 tries again by itself. It then starts the download anew
    /// with another operation, and the first one never reports again. Only such an operation has
    /// an interrupt reason from the start, so a second click on a link is not mistaken for it.
    unsafe fn retried_download(
        operation: &ICoreWebView2DownloadOperation,
        tab_id: u32,
    ) -> windows::core::Result<Option<u32>> {
        unsafe {
            if !was_interrupted(operation)? {
                return Ok(None);
            }
            let (url, bytes) = (uri(operation)?, received(operation)?);
            // The same address can be downloading more than once, so the best match wins.
            let rank = |d: &Running| {
                let interrupted = was_interrupted(&d.operation).ok()?;
                let stopped_here = received(&d.operation).ok()? == bytes;
                Some(match (d.replaced.is_empty(), interrupted) {
                    // Lost its connection since it started.
                    (true, true) => 0,
                    // Was tried again before, went on, and stopped where the new one starts.
                    (false, _) if d.progressed.get() && stopped_here => 1,
                    // WebView2 can report the lost connection late.
                    (true, false) => 2,
                    // Was tried again before and is most likely still running.
                    (false, _) => 3,
                })
            };
            Ok(RUNNING.with_borrow(|running| {
                running
                    .iter()
                    .filter(|(_, d)| d.tab_id == tab_id)
                    .filter(|(_, d)| uri(&d.operation).is_ok_and(|old| old == url))
                    .filter_map(|(&id, d)| Some((rank(d)?, id)))
                    .min()
                    .map(|(_, id)| id)
            }))
        }
    }

    /// Reports a download that is over. Does nothing while it is running, or the second time.
    unsafe fn report_end(
        operation: &ICoreWebView2DownloadOperation,
        id: u32,
        proxy: &EventLoopProxy<UserEvent>,
    ) -> windows::core::Result<()> {
        unsafe {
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
            let Some(download) = RUNNING.with_borrow_mut(|running| running.remove(&id)) else {
                return Ok(());
            };
            // The connection can fail before the person answers.
            WAITING.with_borrow_mut(|waiting| waiting.remove(&id));
            release(&download.path);
            if state == FAILED {
                // WebView2 can leave a part under the file's real name, to resume it later. Zivar
                // cannot resume, so the part must not look like a whole file.
                let _ = std::fs::remove_file(&download.path);
            }
            let _ = proxy.send_event(UserEvent::Download(DownloadEvent::Finished { id, state }));
            Ok(())
        }
    }

    unsafe fn start(
        args: &ICoreWebView2DownloadStartingEventArgs,
        tab_id: u32,
        proxy: &EventLoopProxy<UserEvent>,
        new_id: u32,
    ) -> windows::core::Result<()> {
        unsafe {
            let operation = args.DownloadOperation()?;
            let retried = retried_download(&operation, tab_id)?;
            let id = retried.unwrap_or(new_id);
            let name = file_name(args, &operation)?;
            let mut total = 0i64;
            operation.TotalBytesToReceive(&mut total)?;

            let progressed = Rc::new(Cell::new(false));
            let path = RUNNING.with_borrow_mut(|running| {
                if let Some(download) = running.get_mut(&id) {
                    let old = std::mem::replace(&mut download.operation, operation.clone());
                    download.replaced.push(old);
                    download.progressed = Rc::clone(&progressed);
                    return download.path.clone();
                }
                let path = claim(&storage::downloads_dir(), &name);
                let download = Running {
                    operation: operation.clone(),
                    progressed: Rc::clone(&progressed),
                    replaced: Vec::new(),
                    path: path.clone(),
                    tab_id,
                    keep: false,
                };
                running.insert(id, download);
                path
            });
            args.SetResultFilePath(&HSTRING::from(path.as_path()))?;
            // Zivar lists downloads itself, so WebView2 must not open its own popup.
            args.SetHandled(true)?;

            let _ = proxy.send_event(UserEvent::Download(if retried.is_some() {
                DownloadEvent::Progress { id, received: received(&operation)?.max(0) as u64 }
            } else {
                DownloadEvent::Started {
                    id,
                    tab_id,
                    filename: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                    url: uri(&operation)?,
                    path: path.to_string_lossy().into_owned(),
                    total: u64::try_from(total).ok().filter(|&t| t > 0),
                }
            }));

            let progress_proxy = proxy.clone();
            let last_report = Cell::new(Instant::now());
            operation.add_BytesReceivedChanged(
                &BytesReceivedChangedEventHandler::create(Box::new(move |operation, _| {
                    let Some(operation) = operation else { return Ok(()) };
                    progressed.set(true);
                    if last_report.get().elapsed() < PROGRESS_INTERVAL {
                        return Ok(());
                    }
                    last_report.set(Instant::now());
                    let received = received(&operation)?.max(0) as u64;
                    let _ = progress_proxy
                        .send_event(UserEvent::Download(DownloadEvent::Progress { id, received }));
                    Ok(())
                })),
                &mut 0,
            )?;

            let state_proxy = proxy.clone();
            operation.add_StateChanged(
                &StateChangedEventHandler::create(Box::new(move |operation, _| {
                    let Some(operation) = operation else { return Ok(()) };
                    report_end(&operation, id, &state_proxy)
                })),
                &mut 0,
            )?;
            // WebView2 sometimes cancels a download before it reports that it started.
            report_end(&operation, id, proxy)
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
    fn the_number_of_webview2_is_taken_back() {
        assert_eq!(without_number("a (1).tar.gz", "a.tar.gz"), "a.tar.gz");
        for (suggested, real) in [("a (1).zip", "a (1).zip"), ("a (x).zip", "a.zip"), ("a (1).zip", "a.exe"), ("b.zip", "a.zip")] {
            assert_eq!(without_number(suggested, real), suggested);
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
