//! Lets service workers start that WebView2 leaves waiting.
//!
//! A tab with a request filter makes WebView2 pause every new service worker until it filters that
//! one too, and WebView2 often forgets to let it go on (seen with 159.0.4402.78). All requests of
//! the site then wait for the worker: Gmail never finished loading and said that it was offline.
//! The ad blocker and Zivar's own pages both need such filters, so Zivar lets the workers go on.

use serde::Deserialize;
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;
use webview2_com::{DevToolsProtocolEventReceivedEventHandler, take_pwstr};
use windows::core::{HSTRING, PWSTR};
use wry::{WebView, WebViewExtWindows};

use crate::network::call;

/// Watches all profiles that share the browser process of this webview, for as long as it lives.
pub fn keep_starting(webview: &WebView) {
    let core = webview.webview();
    let handler = DevToolsProtocolEventReceivedEventHandler::create(Box::new(|core, args| {
        let (Some(core), Some(args)) = (core, args) else { return Ok(()) };
        let mut json = PWSTR::null();
        unsafe { args.ParameterObjectAsJson(&mut json)? };
        if let Some(target) = new_worker(&take_pwstr(json)) {
            let_go_on(&core, &target);
        }
        Ok(())
    }));
    let mut token = 0i64;
    let is_listening = unsafe {
        core.GetDevToolsProtocolEventReceiver(&HSTRING::from("Target.targetCreated"))
            .and_then(|receiver| receiver.add_DevToolsProtocolEventReceived(&handler, &mut token))
            .is_ok()
    };
    if is_listening {
        call(&core, "", "Target.setDiscoverTargets", r#"{"discover":true}"#, |_| {});
    }
}

/// A worker that does not wait ignores this.
fn let_go_on(core: &ICoreWebView2, target: &str) {
    let attach = serde_json::json!({ "targetId": target, "flatten": true }).to_string();
    let worker = core.clone();
    call(core, "", "Target.attachToTarget", &attach, move |answer| {
        let answer: serde_json::Value = serde_json::from_str(&answer).unwrap_or_default();
        let Some(session) = answer["sessionId"].as_str() else { return };
        let detach = serde_json::json!({ "sessionId": session }).to_string();
        let core = worker.clone();
        // A session that stays would keep the worker running for good.
        call(&worker, session, "Runtime.runIfWaitingForDebugger", "{}", move |_| {
            call(&core, "", "Target.detachFromTarget", &detach, |_| {});
        });
    });
}

/// The id of a service worker in the event about a new target.
fn new_worker(json: &str) -> Option<String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Created {
        target_info: Target,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Target {
        target_id: String,
        #[serde(rename = "type")]
        kind: String,
    }
    let Created { target_info } = serde_json::from_str(json).ok()?;
    (target_info.kind == "service_worker").then_some(target_info.target_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_service_workers_are_let_go() {
        let created = |kind: &str| {
            format!(
                r#"{{"targetInfo":{{"targetId":"A1","type":"{kind}","title":"","url":"https://mail.google.com/mail/u/0/sw.js","attached":false,"canAccessOpener":false}}}}"#
            )
        };
        assert_eq!(new_worker(&created("service_worker")).as_deref(), Some("A1"));
        assert_eq!(new_worker(&created("page")), None);
        assert_eq!(new_worker(&created("iframe")), None);
        assert_eq!(new_worker("{}"), None);
    }
}
