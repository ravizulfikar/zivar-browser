//! WebView2 events and commands that wry does not expose.

use crate::{UserEvent, connection};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tao::event_loop::EventLoopProxy;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    BasicAuthenticationRequestedEventHandler, CallDevToolsProtocolMethodCompletedHandler,
    ContainsFullScreenElementChangedEventHandler,
    ContentLoadingEventHandler, FaviconChangedEventHandler, FocusChangedEventHandler, GetFaviconCompletedHandler, HistoryChangedEventHandler,
    IsDocumentPlayingAudioChangedEventHandler, NewWindowRequestedEventHandler,
    ProcessFailedEventHandler, ShowSaveAsUICompletedHandler, SourceChangedEventHandler,
    WindowCloseRequestedEventHandler, ZoomFactorChangedEventHandler, take_pwstr,
};
use windows::Win32::System::Com::IStream;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_SHIFT};
use windows::core::{BOOL, HSTRING, Interface, PWSTR, w};
use wry::{WebView, WebViewExtWindows};

pub static BLOCK_POPUPS: AtomicBool = AtomicBool::new(true);

/// When the middle mouse button was last pressed on a page, in milliseconds.
static MIDDLE_PRESSED_AT: AtomicU64 = AtomicU64::new(0);
/// How long after that press a new window still counts as a middle click.
const MIDDLE_CLICK_MS: u64 = 1500;

thread_local! {
    /// Pages that asked for a new window and wait for the tab that will show it.
    static REQUESTS: RefCell<HashMap<u32, NewWindowRequest>> = RefCell::new(HashMap::new());
}

struct NewWindowRequest {
    args: ICoreWebView2NewWindowRequestedEventArgs,
    deferral: ICoreWebView2Deferral,
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

pub fn middle_button_pressed() {
    MIDDLE_PRESSED_AT.store(now_ms(), Ordering::Relaxed);
}

/// Whether the click asks for a tab that opens behind the current one, as in other browsers.
fn wants_background_tab() -> bool {
    let held = |key: i32| unsafe { GetAsyncKeyState(key) } < 0;
    let middle = now_ms().saturating_sub(MIDDLE_PRESSED_AT.swap(0, Ordering::Relaxed));
    (held(VK_CONTROL.0 as i32) || middle < MIDDLE_CLICK_MS) && !held(VK_SHIFT.0 as i32)
}

/// Gives the page its new window. Without a tab the page gets none.
pub fn finish_new_window(request: u32, webview: Option<&WebView>) {
    let Some(request) = REQUESTS.with_borrow_mut(|requests| requests.remove(&request)) else {
        return;
    };
    unsafe {
        if let Some(webview) = webview {
            let _ = request.args.SetNewWindow(&webview.webview());
        }
        let _ = request.deferral.Complete();
    }
}

/// Sends an event each time the focus goes into this webview.
pub fn on_focus(
    webview: &WebView,
    proxy: &EventLoopProxy<UserEvent>,
    event: impl Fn() -> UserEvent + 'static,
) {
    let p = proxy.clone();
    let mut token = 0i64;
    unsafe {
        let _ = webview.controller().add_GotFocus(
            &FocusChangedEventHandler::create(Box::new(move |_, _| {
                let _ = p.send_event(event());
                Ok(())
            })),
            &mut token,
        );
    }
}

/// Signs in to the proxy with the saved name and password. Without them, or when the proxy keeps
/// refusing them, WebView2 asks the person.
pub fn sign_in_to_proxy(webview: &WebView) {
    const TRIES: u32 = 3;
    let Ok(core) = webview.webview().cast::<ICoreWebView2_10>() else { return };
    let tries = std::cell::Cell::new((Instant::now(), 0));
    let mut token = 0i64;
    let _ = unsafe {
        core.add_BasicAuthenticationRequested(
            &BasicAuthenticationRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut uri = PWSTR::null();
                args.Uri(&mut uri)?;
                let Some((username, password)) = connection::login_for(&take_pwstr(uri)) else { return Ok(()) };
                let (since, count) = tries.get();
                let is_recent = since.elapsed() < Duration::from_secs(30);
                if is_recent && count >= TRIES {
                    return Ok(());
                }
                tries.set(if is_recent { (since, count + 1) } else { (Instant::now(), 1) });
                let response = args.Response()?;
                response.SetUserName(&HSTRING::from(username))?;
                response.SetPassword(&HSTRING::from(password))
            })),
            &mut token,
        )
    };
}

pub fn attach(webview: &WebView, id: u32, proxy: &EventLoopProxy<UserEvent>) {
    let core = webview.webview();
    let controller = webview.controller();
    let mut token = 0i64;
    unsafe {
        // Shows where a link leads while the mouse is over it.
        if let Ok(settings) = core.Settings() {
            let _ = settings.SetIsStatusBarEnabled(true);
        }

        // Also fires when a page changes its address without loading a new document.
        let p = proxy.clone();
        let _ = core.add_SourceChanged(
            &SourceChangedEventHandler::create(Box::new(move |core, args| {
                let (Some(core), Some(args)) = (core, args) else { return Ok(()) };
                let mut url = PWSTR::null();
                core.Source(&mut url)?;
                let mut new_document = BOOL::default();
                args.IsNewDocument(&mut new_document)?;
                let _ = p.send_event(UserEvent::UrlChanged {
                    id,
                    url: take_pwstr(url),
                    same_page: !new_document.as_bool(),
                });
                Ok(())
            })),
            &mut token,
        );

        on_focus(webview, proxy, move || UserEvent::PageEntered(id));
        sign_in_to_proxy(webview);

        let p = proxy.clone();
        let _ = core.add_HistoryChanged(
            &HistoryChangedEventHandler::create(Box::new(move |core, _| {
                let Some(core) = core else { return Ok(()) };
                let (mut back, mut forward) = (BOOL::default(), BOOL::default());
                core.CanGoBack(&mut back)?;
                core.CanGoForward(&mut forward)?;
                let _ = p.send_event(UserEvent::HistoryChanged {
                    id,
                    can_go_back: back.as_bool(),
                    can_go_forward: forward.as_bool(),
                });
                Ok(())
            })),
            &mut token,
        );

        let p = proxy.clone();
        let _ = core.add_ContainsFullScreenElementChanged(
            &ContainsFullScreenElementChangedEventHandler::create(Box::new(move |core, _| {
                let Some(core) = core else { return Ok(()) };
                let mut on = BOOL::default();
                core.ContainsFullScreenElement(&mut on)?;
                let _ = p.send_event(UserEvent::PageFullscreen(id, on.as_bool()));
                Ok(())
            })),
            &mut token,
        );

        let p = proxy.clone();
        let _ = core.add_WindowCloseRequested(
            &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
                let _ = p.send_event(UserEvent::PageClosedItself(id));
                Ok(())
            })),
            &mut token,
        );

        let p = proxy.clone();
        let _ = core.add_ContentLoading(
            &ContentLoadingEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut error = BOOL::default();
                args.IsErrorPage(&mut error)?;
                if error.as_bool() {
                    let _ = p.send_event(UserEvent::ErrorPageShown(id));
                }
                Ok(())
            })),
            &mut token,
        );

        let p = proxy.clone();
        let _ = core.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                args.ProcessFailedKind(&mut kind)?;
                if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED {
                    let _ = p.send_event(UserEvent::PageCrashed(id));
                }
                Ok(())
            })),
            &mut token,
        );

        if let Ok(core_8) = core.cast::<ICoreWebView2_8>() {
            let p = proxy.clone();
            let _ = core_8.add_IsDocumentPlayingAudioChanged(
                &IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |core, _| {
                    let Some(core) = core else { return Ok(()) };
                    let mut playing = BOOL::default();
                    core.cast::<ICoreWebView2_8>()?.IsDocumentPlayingAudio(&mut playing)?;
                    let _ = p.send_event(UserEvent::AudioPlaying(id, playing.as_bool()));
                    Ok(())
                })),
                &mut token,
            );
        }

        // Ctrl and the mouse wheel zoom inside WebView2, so the shown percentage must follow.
        let p = proxy.clone();
        let _ = controller.add_ZoomFactorChanged(
            &ZoomFactorChangedEventHandler::create(Box::new(move |controller, _| {
                let Some(controller) = controller else { return Ok(()) };
                let mut factor = 1.0;
                controller.ZoomFactor(&mut factor)?;
                let _ = p.send_event(UserEvent::ZoomChanged(id, factor));
                Ok(())
            })),
            &mut token,
        );

        report_icon(&core, id, proxy);

        let p = proxy.clone();
        let _ = core.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(move |core, args| {
                let (Some(core), Some(args)) = (core, args) else { return Ok(()) };
                new_window(&core, &args, id, &p)
            })),
            &mut token,
        );
    }
}

/// Sends the picture of each page, which the engine got from the website itself.
fn report_icon(core: &ICoreWebView2, id: u32, proxy: &EventLoopProxy<UserEvent>) {
    let Ok(core) = core.cast::<ICoreWebView2_15>() else { return };
    let p = proxy.clone();
    let mut token = 0i64;
    let changed = FaviconChangedEventHandler::create(Box::new(move |core, _| {
        let Some(core) = core else { return Ok(()) };
        let (mut icon, mut page) = (PWSTR::null(), PWSTR::null());
        unsafe {
            core.cast::<ICoreWebView2_15>()?.FaviconUri(&mut icon)?;
            core.Source(&mut page)?;
        }
        let (icon, address) = (take_pwstr(icon), take_pwstr(page));
        if icon.is_empty() {
            return Ok(());
        }
        let p = p.clone();
        let done = GetFaviconCompletedHandler::create(Box::new(move |result, stream| {
            result?;
            if let Some(png) = stream.and_then(|stream| read_stream(&stream, crate::site_icons::LARGEST)) {
                let _ = p.send_event(UserEvent::SiteIcon { id, address, png });
            }
            Ok(())
        }));
        unsafe { core.cast::<ICoreWebView2_15>()?.GetFavicon(COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG, &done) }
    }));
    let _ = unsafe { core.add_FaviconChanged(&changed, &mut token) };
}

/// `None` when there is more than `most` or it cannot be read.
fn read_stream(stream: &IStream, most: usize) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut part = [0u8; 4096];
    loop {
        let mut count = 0;
        unsafe { stream.Read(part.as_mut_ptr().cast(), part.len() as u32, Some(&mut count)) }.ok().ok()?;
        if count == 0 {
            return Some(bytes);
        }
        bytes.extend_from_slice(&part[..count as usize]);
        if bytes.len() > most {
            return None;
        }
    }
}

unsafe fn new_window(
    core: &ICoreWebView2,
    args: &ICoreWebView2NewWindowRequestedEventArgs,
    opener: u32,
    proxy: &EventLoopProxy<UserEvent>,
) -> windows::core::Result<()> {
    static NEXT_REQUEST: AtomicU32 = AtomicU32::new(1);
    unsafe {
        args.SetHandled(true)?;
        let mut url = PWSTR::null();
        args.Uri(&mut url)?;
        let url = take_pwstr(url);

        let mut clicked = BOOL::default();
        args.IsUserInitiated(&mut clicked)?;
        if !clicked.as_bool() && BLOCK_POPUPS.load(Ordering::Relaxed) {
            let _ = proxy.send_event(UserEvent::PopupBlocked(url));
            return Ok(());
        }

        // Links such as mailto: start another program and would leave an empty tab behind.
        let scheme = url.split(':').next().unwrap_or_default().to_ascii_lowercase();
        if !matches!(scheme.as_str(), "" | "http" | "https" | "about" | "blob" | "data" | "file") {
            return core.Navigate(&HSTRING::from(url));
        }

        let request = NEXT_REQUEST.fetch_add(1, Ordering::Relaxed);
        let deferral = args.GetDeferral()?;
        REQUESTS.with_borrow_mut(|requests| {
            requests.insert(request, NewWindowRequest { args: args.clone(), deferral })
        });
        // The tab is made from the event loop, because WebView2 cannot make one inside an event.
        let event =
            UserEvent::NewWindow { opener, url, background: wants_background_tab(), request };
        if proxy.send_event(event).is_err() {
            finish_new_window(request, None);
        }
        Ok(())
    }
}

pub fn go_back(webview: &WebView) {
    let _ = unsafe { webview.webview().GoBack() };
}

pub fn go_forward(webview: &WebView) {
    let _ = unsafe { webview.webview().GoForward() };
}

/// Reloads the page and fetches everything again instead of using the cache.
pub fn hard_reload(webview: &WebView) {
    let _ = unsafe {
        webview.webview().CallDevToolsProtocolMethod(
            w!("Page.reload"),
            w!("{\"ignoreCache\":true}"),
            &CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|_, _| Ok(()))),
        )
    };
}

pub fn set_muted(webview: &WebView, muted: bool) {
    if let Ok(core) = webview.webview().cast::<ICoreWebView2_8>() {
        let _ = unsafe { core.SetIsMuted(muted) };
    }
}

/// Deletes the profile of this webview with all its cookies and sign-ins. `false` when the runtime
/// is too old for it.
pub fn delete_profile(webview: &WebView) -> bool {
    let profile = || unsafe { webview.webview().cast::<ICoreWebView2_13>()?.Profile() };
    profile()
        .and_then(|p| p.cast::<ICoreWebView2Profile8>())
        .and_then(|p| unsafe { p.Delete() })
        .is_ok()
}

/// Opens the "Save as" dialog for the page. `false` when the runtime is too old for it.
pub fn save_page(webview: &WebView) -> bool {
    let handler = ShowSaveAsUICompletedHandler::create(Box::new(|_, _| Ok(())));
    webview
        .webview()
        .cast::<ICoreWebView2_25>()
        .and_then(|core| unsafe { core.ShowSaveAsUI(&handler) })
        .is_ok()
}
