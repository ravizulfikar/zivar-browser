//! Watches the requests of one tab for the network panel, through the DevTools protocol.
//! Nothing runs, and no request is kept, while the panel is closed.

use crate::adblock;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Longest request body that WebView2 sends along, in bytes.
#[cfg(target_os = "windows")]
const MAX_POST_BYTES: usize = 16 * 1024;
/// How much response data WebView2 keeps for the tab, in total and for one response.
#[cfg(target_os = "windows")]
const MAX_BUFFER_BYTES: usize = 8 * 1024 * 1024;
#[cfg(target_os = "windows")]
const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
/// How much of a response the panel shows, in characters.
const MAX_BODY_CHARS: usize = 200_000;

/// The protocol events that say something about a request.
#[cfg(target_os = "windows")]
const EVENTS: [&str; 4] = [
    "Network.requestWillBeSent",
    "Network.responseReceived",
    "Network.loadingFinished",
    "Network.loadingFailed",
];

type Headers = BTreeMap<String, String>;

/// One step in the life of a request, as the panel receives it.
#[derive(Debug, Serialize)]
pub struct Update {
    pub tab: u32,
    /// The DevTools session. Empty for the page itself, set for iframes and workers.
    pub session: String,
    pub id: String,
    #[serde(flatten)]
    pub step: Step,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "step", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Step {
    Sent {
        /// The page load that this request belongs to.
        loader: String,
        kind: String,
        method: String,
        url: String,
        headers: Headers,
        body: Option<String>,
        /// There was a body, but it is a file or too long to pass on.
        body_missing: bool,
        /// The ad blocker stops this request when it is on.
        ad: bool,
        at: f64,
    },
    Answered {
        kind: String,
        status: u16,
        status_text: String,
        mime: String,
        headers: Headers,
        cached: bool,
        at: f64,
    },
    Finished { at: f64, bytes: f64 },
    Failed { at: f64, error: String, canceled: bool },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RequestWillBeSent {
    request_id: String,
    #[serde(default)]
    loader_id: String,
    /// The address of the page or iframe that asked.
    #[serde(rename = "documentURL", default)]
    document_url: String,
    #[serde(rename = "type", default)]
    kind: String,
    request: Request,
    timestamp: f64,
    redirect_response: Option<Response>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Request {
    url: String,
    method: String,
    #[serde(default)]
    headers: Headers,
    post_data: Option<String>,
    #[serde(default)]
    has_post_data: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResponseReceived {
    request_id: String,
    #[serde(rename = "type", default)]
    kind: String,
    timestamp: f64,
    response: Response,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Response {
    status: u16,
    #[serde(default)]
    status_text: String,
    #[serde(default)]
    mime_type: String,
    #[serde(default)]
    headers: Headers,
    #[serde(default)]
    from_disk_cache: bool,
    #[serde(default)]
    encoded_data_length: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LoadingFinished {
    request_id: String,
    timestamp: f64,
    #[serde(default)]
    encoded_data_length: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LoadingFailed {
    request_id: String,
    timestamp: f64,
    #[serde(default)]
    error_text: String,
    #[serde(default)]
    canceled: bool,
    blocked_reason: Option<String>,
    cors_error_status: Option<CorsError>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CorsError {
    cors_error: String,
}

fn answered(kind: String, at: f64, response: Response) -> Step {
    Step::Answered {
        kind,
        status: response.status,
        status_text: response.status_text,
        mime: response.mime_type,
        headers: response.headers,
        cached: response.from_disk_cache,
        at,
    }
}

/// Turns a protocol event into what the panel needs from it: the request id and its next steps.
fn read_event(event: &str, json: &str) -> Option<(String, Vec<Step>)> {
    match event {
        "Network.requestWillBeSent" => {
            let e: RequestWillBeSent = serde_json::from_str(json).ok()?;
            // These never reach the network and can be megabytes long.
            if e.request.url.starts_with("data:") {
                return None;
            }
            let mut steps = Vec::new();
            // A redirect reuses the id, and its answer arrives only with the next request.
            if let Some(response) = e.redirect_response {
                let bytes = response.encoded_data_length;
                steps.push(answered(e.kind.clone(), e.timestamp, response));
                steps.push(Step::Finished { at: e.timestamp, bytes });
            }
            let is_document = e.kind == "Document";
            steps.push(Step::Sent {
                ad: adblock::should_block_request(&e.request.url, &e.document_url, is_document),
                loader: e.loader_id,
                kind: e.kind,
                method: e.request.method,
                url: e.request.url,
                headers: e.request.headers,
                body_missing: e.request.has_post_data && e.request.post_data.is_none(),
                body: e.request.post_data,
                at: e.timestamp,
            });
            Some((e.request_id, steps))
        }
        "Network.responseReceived" => {
            let e: ResponseReceived = serde_json::from_str(json).ok()?;
            Some((e.request_id, vec![answered(e.kind, e.timestamp, e.response)]))
        }
        "Network.loadingFinished" => {
            let e: LoadingFinished = serde_json::from_str(json).ok()?;
            let step = Step::Finished { at: e.timestamp, bytes: e.encoded_data_length };
            Some((e.request_id, vec![step]))
        }
        "Network.loadingFailed" => {
            let e: LoadingFailed = serde_json::from_str(json).ok()?;
            let error = match (e.cors_error_status, e.blocked_reason) {
                (Some(cors), _) => format!("Blocked by CORS ({})", cors.cors_error),
                (None, Some(reason)) => format!("Blocked ({reason})"),
                (None, None) => e.error_text,
            };
            let step = Step::Failed { at: e.timestamp, error, canceled: e.canceled };
            Some((e.request_id, vec![step]))
        }
        _ => None,
    }
}

/// A response body for the panel.
#[derive(Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Body {
    pub text: String,
    /// Only the start is in `text`.
    pub cut: bool,
    /// An image or another file, which `text` leaves out.
    pub binary: bool,
    /// WebView2 did not give the body.
    pub missing: bool,
}

fn read_body(json: &str) -> Body {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Answer {
        body: String,
        base64_encoded: bool,
    }
    match serde_json::from_str::<Answer>(json) {
        Ok(answer) if answer.base64_encoded => Body { binary: true, ..Body::default() },
        Ok(Answer { body: mut text, .. }) => {
            let end = text.char_indices().nth(MAX_BODY_CHARS).map(|(i, _)| i);
            if let Some(end) = end {
                text.truncate(end);
            }
            Body { text, cut: end.is_some(), ..Body::default() }
        }
        Err(_) => Body { missing: true, ..Body::default() },
    }
}

#[cfg(target_os = "windows")]
pub use windows_only::{Monitor, call, follow, request_body, take_updates};

#[cfg(target_os = "windows")]
mod windows_only {
    use super::*;
    use crate::UserEvent;
    use std::cell::{Cell, RefCell};
    use tao::event_loop::EventLoopProxy;
    use webview2_com::Microsoft::Web::WebView2::Win32::*;
    use webview2_com::{
        CallDevToolsProtocolMethodCompletedHandler, DevToolsProtocolEventReceivedEventHandler,
        NavigationStartingEventHandler, take_pwstr,
    };
    use windows::core::{HSTRING, Interface, PWSTR};
    use wry::{WebView, WebViewExtWindows};

    thread_local! {
        /// Steps that the event loop has not passed to the panel yet.
        static UPDATES: RefCell<Vec<Update>> = const { RefCell::new(Vec::new()) };
    }

    pub fn take_updates() -> Vec<Update> {
        UPDATES.with_borrow_mut(std::mem::take)
    }

    /// Watches one tab until it is dropped.
    pub struct Monitor {
        pub tab: u32,
        core: ICoreWebView2,
        receivers: Vec<(ICoreWebView2DevToolsProtocolEventReceiver, i64)>,
        navigation_token: i64,
    }

    /// Makes `monitor` watch the given tab, or nothing.
    pub fn follow(
        monitor: &mut Option<Monitor>,
        tab: Option<(u32, &WebView)>,
        proxy: &EventLoopProxy<UserEvent>,
    ) {
        if monitor.as_ref().map(|m| m.tab) == tab.map(|(id, _)| id) {
            return;
        }
        // Stop the old one first, so that two tabs are never watched at once.
        *monitor = None;
        *monitor = tab.map(|(id, webview)| Monitor::start(id, webview, proxy));
    }

    impl Monitor {
        fn start(tab: u32, webview: &WebView, proxy: &EventLoopProxy<UserEvent>) -> Self {
            let core = webview.webview();
            let mut monitor = Self { tab, core, receivers: Vec::new(), navigation_token: 0 };
            for event in EVENTS {
                let proxy = proxy.clone();
                monitor.listen(event, move |_, session, json| {
                    let Some((id, steps)) = read_event(event, &json) else { return };
                    let was_empty = UPDATES.with_borrow_mut(|updates| {
                        let was_empty = updates.is_empty();
                        updates.extend(steps.into_iter().map(|step| Update {
                            tab,
                            session: session.clone(),
                            id: id.clone(),
                            step,
                        }));
                        was_empty
                    });
                    // One event passes on everything that arrives until the event loop handles it.
                    if was_empty {
                        let _ = proxy.send_event(UserEvent::NetworkActivity);
                    }
                });
            }
            watch_requests(&monitor.core, "");
            monitor.watch_frames_of_next_page();
            monitor
        }

        /// Iframes from other sites and workers report their requests in sessions of their own.
        /// Turning this on while an iframe begins to load can leave the iframe empty for good, so
        /// it waits until the page is being replaced. It then stays on for the pages that follow.
        fn watch_frames_of_next_page(&mut self) {
            self.listen("Target.attachedToTarget", |core, _, json| {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct Attached {
                    session_id: String,
                }
                if let Ok(Attached { session_id }) = serde_json::from_str(&json) {
                    watch_requests(core, &session_id);
                    call(core, &session_id, "Target.setAutoAttach", &auto_attach(true), |_| {});
                }
            });
            let is_on = Cell::new(false);
            let handler = NavigationStartingEventHandler::create(Box::new(move |core, _| {
                if let Some(core) = core.filter(|_| !is_on.replace(true)) {
                    call(&core, "", "Target.setAutoAttach", &auto_attach(true), |_| {});
                }
                Ok(())
            }));
            let _ = unsafe { self.core.add_NavigationStarting(&handler, &mut self.navigation_token) };
        }

        fn listen(
            &mut self,
            event: &str,
            handle: impl Fn(&ICoreWebView2, String, String) + 'static,
        ) {
            let handler = DevToolsProtocolEventReceivedEventHandler::create(Box::new(
                move |core, args| {
                    let (Some(core), Some(args)) = (core, args) else { return Ok(()) };
                    let mut json = PWSTR::null();
                    let mut session = PWSTR::null();
                    unsafe {
                        args.ParameterObjectAsJson(&mut json)?;
                        if let Ok(args) =
                            args.cast::<ICoreWebView2DevToolsProtocolEventReceivedEventArgs2>()
                        {
                            args.SessionId(&mut session)?;
                        }
                    }
                    handle(&core, take_pwstr(session), take_pwstr(json));
                    Ok(())
                },
            ));
            let mut token = 0i64;
            unsafe {
                if let Ok(receiver) = self.core.GetDevToolsProtocolEventReceiver(&HSTRING::from(event))
                {
                    if receiver.add_DevToolsProtocolEventReceived(&handler, &mut token).is_ok() {
                        self.receivers.push((receiver, token));
                    }
                }
            }
        }
    }

    impl Drop for Monitor {
        fn drop(&mut self) {
            for (receiver, token) in &self.receivers {
                let _ = unsafe { receiver.remove_DevToolsProtocolEventReceived(*token) };
            }
            let _ = unsafe { self.core.remove_NavigationStarting(self.navigation_token) };
            // Detaching also ends the watch in iframes and workers.
            call(&self.core, "", "Target.setAutoAttach", &auto_attach(false), |_| {});
            call(&self.core, "", "Network.disable", "{}", |_| {});
        }
    }

    /// New iframes and workers run at once instead of waiting for us, so the very first request of
    /// a worker can be missed. Making them wait left some of them stuck when the panel closed.
    fn auto_attach(on: bool) -> String {
        format!(r#"{{"autoAttach":{on},"waitForDebuggerOnStart":false,"flatten":true}}"#)
    }

    fn watch_requests(core: &ICoreWebView2, session: &str) {
        let limits = format!(
            r#"{{"maxTotalBufferSize":{MAX_BUFFER_BYTES},"maxResourceBufferSize":{MAX_RESPONSE_BYTES},"maxPostDataSize":{MAX_POST_BYTES}}}"#
        );
        call(core, session, "Network.enable", &limits, |_| {});
    }

    /// Calls a DevTools method. `done` gets the answer, which is empty when the call failed.
    pub fn call(
        core: &ICoreWebView2,
        session: &str,
        method: &str,
        params: &str,
        done: impl FnOnce(String) + 'static,
    ) {
        let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(
            move |result, answer| {
                done(if result.is_ok() { answer } else { String::new() });
                Ok(())
            },
        ));
        let (method, params) = (HSTRING::from(method), HSTRING::from(params));
        let _ = unsafe {
            if session.is_empty() {
                core.CallDevToolsProtocolMethod(&method, &params, &handler)
            } else {
                core.cast::<ICoreWebView2_11>().and_then(|core| {
                    let session = HSTRING::from(session);
                    core.CallDevToolsProtocolMethodForSession(&session, &method, &params, &handler)
                })
            }
        };
    }

    /// Fetches the body of a response. It arrives as `UserEvent::NetworkBody`.
    pub fn request_body(
        monitor: Option<&Monitor>,
        tab: u32,
        session: String,
        id: String,
        proxy: &EventLoopProxy<UserEvent>,
    ) {
        let reply = proxy.clone();
        let params = serde_json::json!({ "requestId": id }).to_string();
        let on_session = session.clone();
        let done = move |answer: String| {
            let body = read_body(&answer);
            let _ = reply.send_event(UserEvent::NetworkBody { tab, session, id, body });
        };
        // Only the watched tab still has its responses.
        match monitor.filter(|m| m.tab == tab) {
            Some(m) => call(&m.core, &on_session, "Network.getResponseBody", &params, done),
            None => done(String::new()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_followed_from_start_to_end() {
        let (id, steps) = read_event(
            "Network.requestWillBeSent",
            r#"{"requestId":"7.1","loaderId":"L","documentURL":"https://a.id/","type":"Fetch",
                "timestamp":10.5,"wallTime":1.0,"initiator":{"type":"script"},
                "request":{"url":"https://a.id/api","method":"POST","headers":{"X-A":"1"},
                "postData":"{}","hasPostData":true}}"#,
        )
        .unwrap();
        assert_eq!(id, "7.1");
        let [Step::Sent { loader, kind, method, url, headers, body, body_missing, at, ad }] = &steps[..]
        else {
            panic!("{steps:?}");
        };
        assert_eq!((loader.as_str(), kind.as_str(), method.as_str()), ("L", "Fetch", "POST"));
        assert_eq!((url.as_str(), headers["X-A"].as_str()), ("https://a.id/api", "1"));
        assert_eq!((body.as_deref(), *body_missing, *at), (Some("{}"), false, 10.5));
        assert!(!ad);

        let (_, steps) = read_event(
            "Network.responseReceived",
            r#"{"requestId":"7.1","type":"Fetch","timestamp":10.9,"response":{"status":404,"statusText":"Not Found",
                "mimeType":"application/json","headers":{},"fromDiskCache":true}}"#,
        )
        .unwrap();
        assert!(matches!(&steps[..], [Step::Answered { status: 404, cached: true, .. }]));

        let (_, steps) = read_event(
            "Network.loadingFinished",
            r#"{"requestId":"7.1","timestamp":11.0,"encodedDataLength":120}"#,
        )
        .unwrap();
        assert_eq!(steps, [Step::Finished { at: 11.0, bytes: 120.0 }]);
    }

    #[test]
    fn a_redirect_ends_the_first_request_before_the_next_starts() {
        let (_, steps) = read_event(
            "Network.requestWillBeSent",
            r#"{"requestId":"1","type":"XHR","timestamp":2.0,
                "request":{"url":"https://a.id/new","method":"GET","headers":{}},
                "redirectResponse":{"status":302,"headers":{"location":"/new"},"encodedDataLength":9}}"#,
        )
        .unwrap();
        assert!(matches!(
            &steps[..],
            [Step::Answered { status: 302, .. }, Step::Finished { bytes: 9.0, .. }, Step::Sent { .. }]
        ));
    }

    #[test]
    fn failures_say_why() {
        let error = |json| match read_event("Network.loadingFailed", json).unwrap().1.remove(0) {
            Step::Failed { error, canceled, .. } => (error, canceled),
            step => panic!("{step:?}"),
        };
        assert_eq!(
            error(r#"{"requestId":"1","timestamp":1,"errorText":"net::ERR_ABORTED","canceled":true}"#),
            ("net::ERR_ABORTED".to_string(), true)
        );
        assert_eq!(
            error(
                r#"{"requestId":"1","timestamp":1,"errorText":"net::ERR_FAILED",
                    "corsErrorStatus":{"corsError":"MissingAllowOriginHeader","failedParameter":""}}"#
            ),
            ("Blocked by CORS (MissingAllowOriginHeader)".to_string(), false)
        );
    }

    #[test]
    fn requests_that_the_ad_blocker_stops_are_marked() {
        let json = r#"{"requestId":"1","timestamp":1,"type":"Fetch","documentURL":"https://a.id/",
            "request":{"url":"https://ad.doubleclick.net/x","method":"GET"}}"#;
        let (_, steps) = read_event("Network.requestWillBeSent", json).unwrap();
        assert!(matches!(&steps[..], [Step::Sent { ad: true, .. }]));
    }

    #[test]
    fn inline_data_is_left_out() {
        let json = r#"{"requestId":"1","timestamp":1,"request":{"url":"data:image/png;base64,AA","method":"GET"}}"#;
        assert!(read_event("Network.requestWillBeSent", json).is_none());
    }

    #[test]
    fn long_and_binary_bodies_stay_small() {
        let long = serde_json::json!({ "body": "é".repeat(MAX_BODY_CHARS + 5), "base64Encoded": false });
        let body = read_body(&long.to_string());
        assert!(body.cut);
        assert_eq!(body.text.chars().count(), MAX_BODY_CHARS);
        assert!(read_body(r#"{"body":"AAAA","base64Encoded":true}"#).binary);
        assert!(read_body("").missing);
    }
}
