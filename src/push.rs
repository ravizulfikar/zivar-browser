//! Web push and notification permissions for WebView2, which has no push service of its own.
//!
//! `ui/push.js` sends a page's subscriptions here, `push_service` receives the messages, and
//! WebView2's DevTools protocol passes each one to the service worker of its site.

use crate::UserEvent;
use crate::push_service::{Client, Event, Incoming, Keys, decode, new_channel_id};
use crate::storage;
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};
use tao::event_loop::EventLoopProxy;
use url::Url;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    DevToolsProtocolEventReceivedEventHandler,
    GetNonDefaultPermissionSettingsCompletedHandler, NotificationReceivedEventHandler,
    PermissionRequestedEventHandler,
    SetPermissionStateCompletedHandler, take_pwstr,
};
use windows::Win32::Foundation::HWND;
use windows::core::{BOOL, HSTRING, Interface, PWSTR};
use wry::{WebView, WebViewExtWindows};

pub const PAGE_JS: &str = include_str!("ui/push.js");

/// Messages kept for a site that cannot be reached yet, such as one in a closed container.
const MAX_WAITING: usize = 20;
/// How long a service worker may stay unknown before its subscription counts as abandoned.
const LOST_AFTER: Duration = Duration::from_secs(60);

/// What a page asks for through `ui/push.js`.
#[derive(Debug, Clone, Deserialize)]
pub struct PageRequest {
    op: String,
    request: u32,
    scope: String,
    #[serde(default)]
    key: String,
}

/// The page that waits for an answer.
#[derive(Debug, Clone)]
pub struct Page {
    pub tab: u32,
    pub container: Option<String>,
    pub origin: String,
    request: u32,
}

/// An answer that still has to be sent to its page.
pub struct Reply(pub Page, serde_json::Value);

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Subscription {
    channel: String,
    container: Option<String>,
    origin: String,
    scope: String,
    /// The public key of the site's server, which alone may send to this subscription.
    server_key: String,
    endpoint: String,
    keys: Keys,
    #[serde(default)]
    waiting: Vec<String>,
}

impl Subscription {
    fn is_for(&self, container: Option<&str>, scope: &str) -> bool {
        self.container.as_deref() == container && self.scope == scope
    }

    fn describe(&self) -> serde_json::Value {
        serde_json::json!({
            "endpoint": self.endpoint,
            "serverKey": self.server_key,
            "p256dh": self.keys.p256dh,
            "auth": self.keys.auth,
        })
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Saved {
    server: String,
    uaid: String,
    subscriptions: Vec<Subscription>,
}

/// The service workers of one profile, as WebView2 reports them.
struct Workers {
    core: ICoreWebView2,
    receiver: Option<(ICoreWebView2DevToolsProtocolEventReceiver, i64)>,
    /// The registration number of every scope.
    known: Rc<RefCell<HashMap<String, String>>>,
    since: Instant,
}

impl Drop for Workers {
    fn drop(&mut self) {
        if let Some((receiver, token)) = &self.receiver {
            let _ = unsafe { receiver.remove_DevToolsProtocolEventReceived(*token) };
        }
        call(&self.core, "ServiceWorker.disable", "{}", |_| {});
    }
}

pub struct Push {
    proxy: EventLoopProxy<UserEvent>,
    saved: Saved,
    /// How many undelivered messages `push.json` holds.
    waiting_in_file: usize,
    enabled: bool,
    client: Option<Client>,
    /// Subscriptions that wait for an address from the push server.
    registering: HashMap<String, (Page, Subscription)>,
    workers: HashMap<Option<String>, Workers>,
    /// The service workers that showed a notification since the start, as container and scope.
    shown: HashSet<(Option<String>, String)>,
    closings: Vec<Closing>,
}

fn file_path() -> std::path::PathBuf {
    storage::app_data_dir().join("push.json")
}

impl Push {
    pub fn load(server: &str, enabled: bool, proxy: &EventLoopProxy<UserEvent>) -> Self {
        let mut saved: Saved = std::fs::read_to_string(file_path())
            .ok()
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default();
        // Another server knows nothing of these subscriptions.
        if saved.server != server {
            saved = Saved { server: server.to_string(), ..Saved::default() };
        }
        let mut push = Self {
            proxy: proxy.clone(),
            waiting_in_file: saved.subscriptions.iter().map(|s| s.waiting.len()).sum(),
            saved,
            enabled,
            client: None,
            registering: HashMap::new(),
            workers: HashMap::new(),
            shown: HashSet::new(),
            closings: Vec::new(),
        };
        push.connect_if_needed();
        push
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        self.connect_if_needed();
    }

    /// Keeps a connection only while a site can send something.
    fn connect_if_needed(&mut self) {
        let needed =
            self.enabled && !(self.saved.subscriptions.is_empty() && self.registering.is_empty());
        if !needed {
            self.client = None;
        } else if self.client.is_none() {
            let proxy = self.proxy.clone();
            let (server, uaid) = (self.saved.server.clone(), self.saved.uaid.clone());
            self.client = Some(Client::start(server, uaid, move |event| {
                let _ = proxy.send_event(UserEvent::Push(event));
            }));
        }
    }

    fn save(&self) {
        let path = file_path();
        let unfinished = path.with_extension("json.tmp");
        if let Ok(json) = serde_json::to_string(&self.saved) {
            if std::fs::write(&unfinished, json).is_ok() {
                let _ = std::fs::rename(&unfinished, &path);
            }
        }
    }

    /// Handles what a page asks. Without a reply here, one follows after the push server answers.
    pub fn request(
        &mut self,
        tab: &crate::Tab,
        address: &str,
        request: PageRequest,
    ) -> Option<Reply> {
        let origin = origin_of(address)?;
        let page = Page {
            tab: tab.id,
            container: tab.container.clone(),
            origin,
            request: request.request,
        };
        let container = page.container.as_deref();
        let in_scope = origin_of(&request.scope).as_ref() == Some(&page.origin);
        let found = self
            .saved
            .subscriptions
            .iter()
            .position(|s| in_scope && !tab.incognito && s.is_for(container, &request.scope));

        match request.op.as_str() {
            // Asked right before a page shows a notification through its service worker.
            "enabled" => {
                if in_scope && self.enabled {
                    self.shown.insert((page.container.clone(), request.scope));
                }
                Some(value(page, self.enabled.into()))
            }
            "get" => {
                let found = found.map(|i| self.saved.subscriptions[i].describe());
                Some(value(page, found.into()))
            }
            "unsubscribe" => {
                if let Some(i) = found {
                    let channel = self.saved.subscriptions[i].channel.clone();
                    self.forget(|s| s.channel == channel);
                }
                Some(value(page, found.is_some().into()))
            }
            "subscribe" => {
                let key_fits = decode(&request.key).is_some_and(|k| k.len() == 65 && k[0] == 4);
                if !in_scope || !key_fits || tab.incognito || !self.enabled {
                    return Some(denied(page));
                }
                if let Some(found) = found.map(|i| &self.saved.subscriptions[i]) {
                    if found.server_key != request.key {
                        return Some(error(
                            page,
                            "InvalidStateError",
                            "Registration failed - A subscription with a different applicationServerKey already exists; to change it, unsubscribe then resubscribe.",
                        ));
                    }
                }
                // The page says that it is allowed to, but only the profile knows.
                let proxy = self.proxy.clone();
                let origin = page.origin.clone();
                may_notify(&tab.webview.webview(), &origin, move |allowed| {
                    let _ = proxy.send_event(UserEvent::PushPermission {
                        page,
                        scope: request.scope,
                        key: request.key,
                        allowed,
                    });
                });
                None
            }
            _ => None,
        }
    }

    /// Goes on with a subscription once it is known whether the site may show notifications.
    pub fn subscribe(
        &mut self,
        page: Page,
        scope: String,
        key: String,
        allowed: bool,
    ) -> Option<Reply> {
        if !allowed || !self.enabled {
            return Some(denied(page));
        }
        let known = |s: &&Subscription| {
            s.is_for(page.container.as_deref(), &scope) && s.server_key == key
        };
        if let Some(found) = self.saved.subscriptions.iter().find(known) {
            let found = found.describe();
            return Some(value(page, found));
        }
        let (Some(channel), Some(keys)) = (new_channel_id(), Keys::generate()) else {
            return Some(unreachable_service(page));
        };
        let subscription = Subscription {
            channel: channel.clone(),
            container: page.container.clone(),
            origin: page.origin.clone(),
            scope,
            server_key: key.clone(),
            endpoint: String::new(),
            keys,
            waiting: Vec::new(),
        };
        self.registering.insert(channel.clone(), (page, subscription));
        self.connect_if_needed();
        if let Some(client) = &self.client {
            client.register(channel, key);
        }
        None
    }

    /// Handles news from the push server. `true` when messages wait to be delivered.
    pub fn received(&mut self, event: Event) -> (Option<Reply>, bool) {
        match event {
            Event::Identified(uaid) => {
                if self.saved.uaid != uaid {
                    // Sites notice on their next visit that they have to subscribe again.
                    self.saved.uaid = uaid;
                    self.saved.subscriptions.clear();
                    self.save();
                }
                (None, false)
            }
            Event::Registered { channel, endpoint } => {
                let Some((page, mut subscription)) = self.registering.remove(&channel) else {
                    return (None, false);
                };
                let Some(endpoint) = endpoint else {
                    self.connect_if_needed();
                    return (Some(unreachable_service(page)), false);
                };
                subscription.endpoint = endpoint;
                let answer = subscription.describe();
                let (container, scope) =
                    (subscription.container.clone(), subscription.scope.clone());
                self.forget(|s| s.is_for(container.as_deref(), &scope));
                self.saved.subscriptions.push(subscription);
                self.save();
                self.connect_if_needed();
                (Some(value(page, answer)), false)
            }
            Event::Message(message) => (None, self.accept(message)),
        }
    }

    fn accept(&mut self, message: Incoming) -> bool {
        let Some(client) = &self.client else { return false };
        client.ack(message.channel.clone(), message.version);
        let found = self.saved.subscriptions.iter_mut().find(|s| s.channel == message.channel);
        let Some(subscription) = found else {
            client.unregister(message.channel);
            return false;
        };
        let text = match message.data.as_deref() {
            None | Some("") => Some(Vec::new()),
            Some(data) => decode(data).and_then(|data| {
                subscription.keys.decrypt(&data, &message.headers.unwrap_or_default())
            }),
        };
        let Some(text) = text else { return false };
        // The DevTools protocol takes text only. Sites send JSON, so nothing is lost.
        subscription.waiting.push(String::from_utf8_lossy(&text).into_owned());
        if subscription.waiting.len() > MAX_WAITING {
            subscription.waiting.remove(0);
        }
        true
    }

    /// Hands waiting messages to their service workers. `webview_of` finds a page or toolbar in the
    /// profile of a container, because only that can reach the service workers of the profile.
    pub fn deliver<'a>(&mut self, webview_of: impl Fn(Option<&str>) -> Option<&'a WebView>) {
        if !self.saved.subscriptions.iter().any(|s| !s.waiting.is_empty()) {
            return;
        }
        let mut lost = Vec::new();
        for subscription in self.saved.subscriptions.iter_mut().filter(|s| !s.waiting.is_empty()) {
            let container = &subscription.container;
            let Some(webview) = webview_of(container.as_deref()) else {
                self.workers.remove(container);
                continue;
            };
            let core = webview.webview();
            if self.workers.get(container).is_none_or(|w| w.core != core) {
                self.workers.insert(container.clone(), watch_workers(core, &self.proxy));
            }
            let workers = &self.workers[container];
            let registration = workers.known.borrow().get(&subscription.scope).cloned();
            let Some(registration) = registration else {
                if workers.since.elapsed() > LOST_AFTER {
                    lost.push(subscription.channel.clone());
                }
                continue;
            };
            let messages = std::mem::take(&mut subscription.waiting);
            self.shown.insert((container.clone(), subscription.scope.clone()));
            let (core, proxy) = (workers.core.clone(), self.proxy.clone());
            let (origin, channel) = (subscription.origin.clone(), subscription.channel.clone());
            may_notify(&workers.core, &subscription.origin, move |allowed| {
                if !allowed {
                    let _ = proxy.send_event(UserEvent::PushRevoked(channel));
                    return;
                }
                for data in messages {
                    let params = serde_json::json!({
                        "origin": origin, "registrationId": registration, "data": data,
                    });
                    call(&core, "ServiceWorker.deliverPushMessage", &params.to_string(), |_| {});
                }
            });
        }
        self.forget(|s| lost.contains(&s.channel));
        // Also when nothing waits any more, or the next start would deliver the same again.
        let waiting: usize = self.saved.subscriptions.iter().map(|s| s.waiting.len()).sum();
        if waiting != self.waiting_in_file {
            self.waiting_in_file = waiting;
            self.save();
        }
    }

    /// Ends a subscription whose site may no longer show notifications.
    pub fn revoked(&mut self, channel: &str) {
        self.forget(|s| s.channel == channel);
    }

    /// Ends every subscription of a profile, after its data was cleared or its container deleted.
    pub fn forget_profile(&mut self, container: Option<&str>) {
        self.forget(|s| s.container.as_deref() == container);
    }

    fn forget(&mut self, matches: impl Fn(&Subscription) -> bool) {
        let before = self.saved.subscriptions.len();
        let client = &self.client;
        self.saved.subscriptions.retain(|s| {
            let gone = matches(s);
            if let Some(client) = client.as_ref().filter(|_| gone) {
                client.unregister(s.channel.clone());
            }
            !gone
        });
        if self.saved.subscriptions.len() != before {
            self.save();
            self.connect_if_needed();
        }
    }

    /// Closes every notification before Zivar quits, because one that stays would keep WebView2
    /// running for good. `UserEvent::PushClosing` follows until `is_closed` says that Zivar can quit.
    pub fn close_all<'a>(
        &mut self,
        toolbar: &WebView,
        webview_of: impl Fn(Option<&str>) -> Option<&'a WebView>,
        pages: impl Iterator<Item = &'a crate::Tab>,
    ) {
        self.client = None;
        // A container without a tab closed its notifications together with its last tab.
        let shown = self
            .shown
            .drain()
            .filter_map(|(container, scope)| Some((webview_of(container.as_deref())?, scope)))
            .collect();
        self.close(toolbar, shown, pages.filter(|tab| ask_page(tab)).map(|tab| tab.id).collect(), None);
        let until = Instant::now() + QUIT_WITHIN;
        self.closings.iter_mut().for_each(|closing| closing.until = closing.until.min(until));
    }

    /// Drops a tab once the notifications that nothing reaches without it are closed: those of its
    /// page, and those of its container when this is the last tab in it.
    pub fn close_tab(&mut self, toolbar: &WebView, tab: crate::Tab, is_last: bool) {
        let mut scopes = Vec::new();
        if is_last && tab.container.is_some() {
            let of_tab = |(container, _): &(Option<String>, String)| *container == tab.container;
            scopes.extend(self.shown.extract_if(of_tab).map(|(_, scope)| scope));
        }
        let asks_page = tab.notifying_until.is_some() && ask_page(&tab);
        if scopes.is_empty() && !asks_page {
            return;
        }
        let pages = asks_page.then_some(tab.id).into_iter().collect();
        let tab = Rc::new(tab);
        let shown = scopes.into_iter().map(|scope| (&tab.webview, scope)).collect();
        self.close(toolbar, shown, pages, Some(Rc::clone(&tab)));
    }

    fn close(
        &mut self,
        toolbar: &WebView,
        shown: Vec<(&WebView, String)>,
        pages: HashSet<u32>,
        tab: Option<Rc<crate::Tab>>,
    ) {
        let left: Rc<RefCell<Vec<Shown>>> = Rc::default();
        for (i, (webview, scope)) in shown.into_iter().enumerate() {
            let core = webview.webview();
            let params = serde_json::json!({ "scopeURL": scope }).to_string();
            left.borrow_mut().push(Shown { profile: None, scope });
            let list = Rc::clone(&left);
            call(&core, "Target.getTargetInfo", "{}", move |answer| {
                if let Some(target) = read_target(&answer) {
                    list.borrow_mut()[i].profile = Some(target.browser_context_id);
                }
            });
            // Only a running service worker can close its notifications.
            call(&core, "ServiceWorker.enable", "{}", |_| {});
            call(&core, "ServiceWorker.startWorker", &params, |_| {});
        }
        self.closings.push(Closing {
            core: toolbar.webview(),
            left,
            asked: Rc::default(),
            pages,
            until: Instant::now() + CLOSE_WITHIN,
            _tab: tab,
        });
        // An earlier one keeps the event coming.
        if self.closings.len() == 1 {
            let _ = self.proxy.send_event(UserEvent::PushClosing);
        }
    }

    /// A page closed the notifications that it showed itself.
    pub fn page_closed(&mut self, tab: u32) {
        for closing in &mut self.closings {
            closing.pages.remove(&tab);
        }
    }

    /// Goes on with closing notifications. `true` when all are closed or it took too long.
    pub fn is_closed(&mut self) -> bool {
        self.closings.retain(|closing| {
            let done = closing.left.borrow().is_empty() && closing.pages.is_empty();
            !done && Instant::now() < closing.until
        });
        if self.closings.is_empty() {
            return true;
        }
        self.closings.iter().for_each(Closing::ask_new_workers);
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            let _ = proxy.send_event(UserEvent::PushClosing);
        });
        false
    }

    /// Lets go of a webview that is about to close.
    pub fn release(&mut self, webview: &WebView) {
        let core = webview.webview();
        self.workers.retain(|_, workers| workers.core != core);
    }
}

/// How long a closed tab may live on for its notifications. A slow computer needs a while.
const CLOSE_WITHIN: Duration = Duration::from_secs(30);

/// The same for quitting, when the window is gone already.
const QUIT_WITHIN: Duration = Duration::from_secs(5);

/// Asks a page to close the notifications that it showed itself. It answers with
/// `notifications_closed`.
fn ask_page(tab: &crate::Tab) -> bool {
    // A paused page would not answer.
    crate::resume_webview(&tab.webview, true);
    let ask = HSTRING::from(r#"{"zivarCloseNotifications":true}"#);
    unsafe { tab.webview.webview().PostWebMessageAsJson(&ask) }.is_ok()
}

/// A service worker with notifications, in the profile that DevTools names once it is asked.
struct Shown {
    profile: Option<String>,
    scope: String,
}

struct Closing {
    core: ICoreWebView2,
    /// The service workers that did not confirm yet.
    left: Rc<RefCell<Vec<Shown>>>,
    /// The targets that were asked already.
    asked: Rc<RefCell<HashSet<String>>>,
    /// The tabs whose page did not confirm yet.
    pages: HashSet<u32>,
    until: Instant,
    /// Keeps the page and the profile of a closed tab alive.
    _tab: Option<Rc<crate::Tab>>,
}

impl Closing {
    fn ask_new_workers(&self) {
        const CLOSE_ALL: &str = "registration.getNotifications().then((all) => { all.forEach((n) => n.close()); return registration.scope; })";
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Targets {
            target_infos: Vec<Target>,
        }
        // Without its profile, an answer could count for the same site in another container.
        if self.left.borrow().iter().any(|shown| shown.profile.is_none()) {
            return;
        }
        let (core, left, asked) = (self.core.clone(), Rc::clone(&self.left), Rc::clone(&self.asked));
        call(&self.core, "Target.getTargets", "{}", move |answer| {
            let Ok(Targets { target_infos }) = serde_json::from_str(&answer) else { return };
            for target in target_infos {
                let profile = target.browser_context_id;
                let is_wanted = target.kind == "service_worker"
                    && left.borrow().iter().any(|s| s.profile.as_ref() == Some(&profile));
                if !is_wanted || !asked.borrow_mut().insert(target.target_id.clone()) {
                    continue;
                }
                let attach =
                    serde_json::json!({ "targetId": target.target_id, "flatten": true }).to_string();
                let (worker, left) = (core.clone(), Rc::clone(&left));
                call(&core, "Target.attachToTarget", &attach, move |answer| {
                    let answer: serde_json::Value = serde_json::from_str(&answer).unwrap_or_default();
                    let Some(session) = answer["sessionId"].as_str() else { return };
                    let run = serde_json::json!({
                        "expression": CLOSE_ALL, "awaitPromise": true, "returnByValue": true,
                    });
                    let done = move |answer: String| {
                        let answer: serde_json::Value =
                            serde_json::from_str(&answer).unwrap_or_default();
                        if let Some(scope) = answer["result"]["value"].as_str() {
                            left.borrow_mut().retain(|s| {
                                s.scope != scope || s.profile.as_ref() != Some(&profile)
                            });
                        }
                    };
                    let run = run.to_string();
                    crate::network::call(&worker, session, "Runtime.evaluate", &run, done);
                });
            }
        });
    }
}

/// `https://site.id` for any address of that site. Pages without a site have none.
fn origin_of(address: &str) -> Option<String> {
    let origin = Url::parse(address).ok()?.origin();
    origin.is_tuple().then(|| origin.ascii_serialization())
}

fn value(page: Page, value: serde_json::Value) -> Reply {
    let request = page.request;
    Reply(page, serde_json::json!({ "request": request, "value": value }))
}

fn error(page: Page, name: &str, message: &str) -> Reply {
    let request = page.request;
    Reply(page, serde_json::json!({ "request": request, "error": name, "message": message }))
}

fn denied(page: Page) -> Reply {
    error(page, "NotAllowedError", "Registration failed - permission denied")
}

fn unreachable_service(page: Page) -> Reply {
    error(page, "AbortError", "Registration failed - push service not available")
}

/// Answers a page, unless its tab has moved on to another site.
pub fn answer(webview: &WebView, reply: &Reply) {
    if webview.url().ok().and_then(|url| origin_of(&url)).as_ref() == Some(&reply.0.origin) {
        // A message instead of a script, because WebView2 counts a script as a click by the person.
        let json = serde_json::json!({ "zivarPush": reply.1 }).to_string();
        let _ = unsafe { webview.webview().PostWebMessageAsJson(&HSTRING::from(json)) };
    }
}

fn call(core: &ICoreWebView2, method: &str, params: &str, done: impl FnOnce(String) + 'static) {
    crate::network::call(core, "", method, params, done);
}

fn watch_workers(core: ICoreWebView2, proxy: &EventLoopProxy<UserEvent>) -> Workers {
    let known = Rc::new(RefCell::new(HashMap::new()));
    let (list, proxy) = (Rc::clone(&known), proxy.clone());
    let handler = DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        let mut json = PWSTR::null();
        unsafe { args.ParameterObjectAsJson(&mut json)? };
        if update_workers(&mut list.borrow_mut(), &take_pwstr(json)) {
            let _ = proxy.send_event(UserEvent::PushDeliver);
        }
        Ok(())
    }));
    let mut token = 0i64;
    let receiver = unsafe {
        core.GetDevToolsProtocolEventReceiver(&HSTRING::from(
            "ServiceWorker.workerRegistrationUpdated",
        ))
        .ok()
        .filter(|r| r.add_DevToolsProtocolEventReceived(&handler, &mut token).is_ok())
    };
    // Turning this on also reports every service worker that is already there.
    call(&core, "ServiceWorker.enable", "{}", |_| {});
    Workers { core, receiver: receiver.map(|r| (r, token)), known, since: Instant::now() }
}

/// `true` when a service worker was added.
fn update_workers(known: &mut HashMap<String, String>, json: &str) -> bool {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Registration {
        registration_id: String,
        #[serde(rename = "scopeURL")]
        scope: String,
        is_deleted: bool,
    }
    #[derive(Deserialize)]
    struct Updated {
        registrations: Vec<Registration>,
    }
    let Ok(Updated { registrations }) = serde_json::from_str(json) else { return false };
    let mut added = false;
    for r in registrations {
        if !r.is_deleted {
            added |= known.insert(r.scope, r.registration_id).is_none();
        } else if known.get(&r.scope) == Some(&r.registration_id) {
            known.remove(&r.scope);
        }
    }
    added
}

// ---- Permission to show notifications ----

/// A site that waits for the person to allow or block its notifications.
#[derive(Debug, Clone, Serialize)]
pub struct Ask {
    pub id: u32,
    pub tab: u32,
    pub origin: String,
}

/// A site that was allowed or blocked before.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Site {
    pub origin: String,
    pub container: Option<String>,
    pub allowed: bool,
}

thread_local! {
    static ASKED: RefCell<HashMap<u32, (ICoreWebView2PermissionRequestedEventArgs, ICoreWebView2Deferral)>> =
        RefCell::new(HashMap::new());
    static NEXT_ASK: Cell<u32> = const { Cell::new(1) };
}

/// Asks the person before a site may show notifications. WebView2 has no question of its own.
pub fn attach(webview: &WebView, tab: u32, incognito: bool, proxy: &EventLoopProxy<UserEvent>) {
    let core = webview.webview();
    let mut token = 0i64;
    // Sites that were allowed before stay quiet while notifications are off.
    let silence = NotificationReceivedEventHandler::create(Box::new(|_, args| match args {
        Some(args) if !crate::notifications_enabled() => unsafe { args.SetHandled(true) },
        _ => Ok(()),
    }));
    if let Ok(core) = core.cast::<ICoreWebView2_24>() {
        let _ = unsafe { core.add_NotificationReceived(&silence, &mut token) };
    }

    let proxy = proxy.clone();
    let handler = PermissionRequestedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
        unsafe { args.PermissionKind(&mut kind)? };
        if kind != COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS {
            return Ok(());
        }
        let mut uri = PWSTR::null();
        unsafe { args.Uri(&mut uri)? };
        let origin = origin_of(&take_pwstr(uri));
        let Some(origin) = origin.filter(|_| crate::notifications_enabled() && !incognito) else {
            return deny_for_now(&args);
        };
        let id = NEXT_ASK.replace(NEXT_ASK.get() + 1);
        let deferral = unsafe { args.GetDeferral()? };
        ASKED.with_borrow_mut(|asked| asked.insert(id, (args, deferral)));
        let ask = Ask { id, tab, origin };
        if proxy.send_event(UserEvent::NotificationAsk(ask)).is_err() {
            answer_ask(id, None);
        }
        Ok(())
    }));
    let _ = unsafe { core.add_PermissionRequested(&handler, &mut token) };
}

/// The site may ask again on its next visit.
fn deny_for_now(args: &ICoreWebView2PermissionRequestedEventArgs) -> windows::core::Result<()> {
    unsafe {
        args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)?;
        args.cast::<ICoreWebView2PermissionRequestedEventArgs3>()?.SetSavesInProfile(false)
    }
}

/// Without an answer the site gets nothing now, but may ask again later.
pub fn answer_ask(id: u32, allowed: Option<bool>) {
    let Some((args, deferral)) = ASKED.with_borrow_mut(|asked| asked.remove(&id)) else { return };
    let _ = match allowed {
        Some(true) => unsafe { args.SetState(COREWEBVIEW2_PERMISSION_STATE_ALLOW) },
        Some(false) => unsafe { args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY) },
        None => deny_for_now(&args),
    };
    let _ = unsafe { deferral.Complete() };
}

fn profile(core: &ICoreWebView2) -> windows::core::Result<ICoreWebView2Profile4> {
    unsafe { core.cast::<ICoreWebView2_13>()?.Profile()?.cast() }
}

/// Reads which sites of a profile were allowed or blocked.
pub fn read_sites(
    core: &ICoreWebView2,
    container: Option<String>,
    done: impl FnOnce(Vec<Site>) + 'static,
) {
    let handler = GetNonDefaultPermissionSettingsCompletedHandler::create(Box::new(
        move |_, settings| {
            let mut sites = Vec::new();
            if let Some(settings) = settings {
                let mut count = 0;
                unsafe { settings.Count(&mut count)? };
                for i in 0..count {
                    let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
                    let mut state = COREWEBVIEW2_PERMISSION_STATE::default();
                    let mut origin = PWSTR::null();
                    unsafe {
                        let setting = settings.GetValueAtIndex(i)?;
                        setting.PermissionKind(&mut kind)?;
                        setting.PermissionState(&mut state)?;
                        setting.PermissionOrigin(&mut origin)?;
                    }
                    let origin = origin_of(&take_pwstr(origin));
                    if let (COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS, Some(origin)) =
                        (kind, origin)
                    {
                        let allowed = state == COREWEBVIEW2_PERMISSION_STATE_ALLOW;
                        sites.push(Site { origin, container: container.clone(), allowed });
                    }
                }
            }
            done(sites);
            Ok(())
        },
    ));
    let _ = profile(core).and_then(|p| unsafe { p.GetNonDefaultPermissionSettings(&handler) });
}

fn may_notify(core: &ICoreWebView2, origin: &str, done: impl FnOnce(bool) + 'static) {
    let origin = origin.to_string();
    read_sites(core, None, move |sites| {
        done(sites.iter().any(|s| s.allowed && s.origin == origin));
    });
}

/// Changes what was answered before. Without `allowed` the site has to ask again.
pub fn set_site(
    core: &ICoreWebView2,
    origin: &str,
    allowed: Option<bool>,
    done: impl FnOnce() + 'static,
) {
    let state = match allowed {
        Some(true) => COREWEBVIEW2_PERMISSION_STATE_ALLOW,
        Some(false) => COREWEBVIEW2_PERMISSION_STATE_DENY,
        None => COREWEBVIEW2_PERMISSION_STATE_DEFAULT,
    };
    let handler = SetPermissionStateCompletedHandler::create(Box::new(move |_| {
        done();
        Ok(())
    }));
    let _ = profile(core).and_then(|p| unsafe {
        p.SetPermissionState(
            COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS,
            &HSTRING::from(origin),
            state,
            &handler,
        )
    });
}

// ---- Pages that a click on a notification opens ----

/// How long to look for the window that WebView2 makes for such a page.
const HIDE_FOR: Duration = Duration::from_millis(1500);

/// A service worker may open a page when its notification is clicked. WebView2 shows that page in
/// a bare window of its own, so this closes the window and reports the address for a normal tab.
pub struct OpenedPages {
    receivers: Vec<ICoreWebView2DevToolsProtocolEventReceiver>,
    /// Which container every profile belongs to, by the name that DevTools has for the profile.
    containers: Rc<RefCell<HashMap<String, String>>>,
}

impl OpenedPages {
    pub fn watch(toolbar: &WebView, proxy: &EventLoopProxy<UserEvent>) -> Self {
        let core = toolbar.webview();
        let containers: Rc<RefCell<HashMap<String, String>>> = Rc::default();
        let (names, proxy) = (Rc::clone(&containers), proxy.clone());
        let mut browser_process = 0u32;
        let _ = unsafe { core.BrowserProcessId(&mut browser_process) };
        let handler = DevToolsProtocolEventReceivedEventHandler::create(Box::new(
            move |core, args| {
                let (Some(core), Some(args)) = (core, args) else { return Ok(()) };
                let mut json = PWSTR::null();
                unsafe { args.ParameterObjectAsJson(&mut json)? };
                let Some(target) = page_without_tab(&take_pwstr(json)) else { return Ok(()) };
                let close = serde_json::json!({ "targetId": target.target_id }).to_string();
                call(&core, "Target.closeTarget", &close, |_| {});
                std::thread::spawn(move || hide_new_window(browser_process));
                let container = names.borrow().get(&target.browser_context_id).cloned();
                let _ = proxy.send_event(UserEvent::NotificationPage { url: target.url, container });
                Ok(())
            },
        ));
        let mut token = 0i64;
        let receiver = unsafe {
            core.GetDevToolsProtocolEventReceiver(&HSTRING::from("Target.targetCreated"))
                .ok()
                .filter(|r| r.add_DevToolsProtocolEventReceived(&handler, &mut token).is_ok())
        };
        call(&core, "Target.setDiscoverTargets", r#"{"discover":true}"#, |_| {});
        Self { receivers: receiver.into_iter().collect(), containers }
    }

    /// Learns which profile a container uses, from one of its tabs. The name changes when all tabs
    /// of the container were closed in between, so this is asked again for every page.
    pub fn learn_container(&self, webview: &WebView, container: &str) {
        if self.receivers.is_empty() {
            return;
        }
        let (names, container) = (Rc::clone(&self.containers), container.to_string());
        call(&webview.webview(), "Target.getTargetInfo", "{}", move |answer| {
            if let Some(target) = read_target(&answer) {
                names.borrow_mut().insert(target.browser_context_id, container);
            }
        });
    }
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Target {
    target_id: String,
    #[serde(rename = "type")]
    kind: String,
    url: String,
    #[serde(default)]
    attached: bool,
    #[serde(default)]
    opener_id: Option<String>,
    #[serde(default)]
    browser_context_id: String,
}

/// Reads the target in the answer to `Target.getTargetInfo` or in the event about a new one.
fn read_target(json: &str) -> Option<Target> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Answer {
        target_info: Target,
    }
    serde_json::from_str::<Answer>(json).ok().map(|answer| answer.target_info)
}

/// Zivar's own tabs start without an address, and the ones that a page opens name that page.
fn page_without_tab(json: &str) -> Option<Target> {
    let target = read_target(json)?;
    let is_web = target.url.starts_with("https://") || target.url.starts_with("http://");
    (target.kind == "page" && is_web && !target.attached && target.opener_id.is_none())
        .then_some(target)
}

/// The window can come up shortly after its page was closed, so it is hidden the moment it shows.
fn hide_new_window(browser_process: u32) {
    use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindowAsync};
    let start = Instant::now();
    while start.elapsed() < HIDE_FOR {
        for (window, title) in browser_windows(browser_process) {
            // The notifications themselves have no title.
            if title == "Untitled" {
                let _ = unsafe { ShowWindowAsync(window, SW_HIDE) };
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Takes the notifications off the screen when Zivar quits. A click on one that stays would open
/// its page in a window without Zivar. This only hides them, see `Push::close_all`.
pub fn hide_notifications(toolbar: &WebView) {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
    let mut browser_process = 0u32;
    let _ = unsafe { toolbar.webview().BrowserProcessId(&mut browser_process) };
    for (window, _) in browser_windows(browser_process) {
        let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

/// The visible windows that WebView2 made itself, with their titles. Tabs are not among them,
/// because they are inside Zivar's window.
fn browser_windows(browser_process: u32) -> Vec<(HWND, String)> {
    use windows::Win32::Foundation::LPARAM;
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
    };

    unsafe extern "system" fn collect(window: HWND, list: LPARAM) -> BOOL {
        let list = unsafe { &mut *(list.0 as *mut Vec<HWND>) };
        list.push(window);
        true.into()
    }

    let mut windows: Vec<HWND> = Vec::new();
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut windows as isize)) };
    windows
        .into_iter()
        .filter_map(|window| {
            let (mut process, mut class, mut title) = (0u32, [0u16; 32], [0u16; 32]);
            unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
            if process != browser_process || !unsafe { IsWindowVisible(window) }.as_bool() {
                return None;
            }
            let class_len = unsafe { GetClassNameW(window, &mut class) }.max(0) as usize;
            let title_len = unsafe { GetWindowTextW(window, &mut title) }.max(0) as usize;
            (String::from_utf16_lossy(&class[..class_len]) == "Chrome_WidgetWin_1")
                .then(|| (window, String::from_utf16_lossy(&title[..title_len])))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins_have_no_path() {
        assert_eq!(origin_of("https://a.id/x?y#z").as_deref(), Some("https://a.id"));
        assert_eq!(origin_of("http://localhost:8000/").as_deref(), Some("http://localhost:8000"));
        assert_eq!(origin_of("about:blank"), None);
        assert_eq!(origin_of("data:text/html,x"), None);
    }

    #[test]
    fn service_workers_are_known_until_they_are_deleted() {
        let mut known = HashMap::new();
        let json = |id: &str, deleted: bool| {
            format!(
                r#"{{"registrations":[{{"registrationId":"{id}","scopeURL":"https://a.id/","isDeleted":{deleted}}}]}}"#
            )
        };
        assert!(update_workers(&mut known, &json("1", false)));
        assert!(!update_workers(&mut known, &json("1", false)));
        update_workers(&mut known, &json("2", false));
        // The end of the old one must not hide the new one.
        update_workers(&mut known, &json("1", true));
        assert_eq!(known["https://a.id/"], "2");
        update_workers(&mut known, &json("2", true));
        assert!(known.is_empty());
    }

    #[test]
    fn only_a_page_from_a_notification_has_no_tab() {
        let created = |rest: &str| {
            page_without_tab(&format!(r#"{{"targetInfo":{{"targetId":"T","title":"",{rest}}}}}"#))
        };
        // Seen in WebView2 159.
        let opened = created(
            r#""type":"page","url":"https://a.id/","attached":false,"browserContextId":"C""#,
        );
        assert_eq!(opened.unwrap().browser_context_id, "C");
        assert!(created(r#""type":"page","url":"","attached":false"#).is_none());
        assert!(created(r#""type":"other","url":"","attached":false,"openerId":"P""#).is_none());
        assert!(
            created(r#""type":"page","url":"https://a.id/","attached":false,"openerId":"P""#)
                .is_none()
        );
        assert!(created(r#""type":"page","url":"https://a.id/","attached":true"#).is_none());
        assert!(created(r#""type":"service_worker","url":"https://a.id/s.js""#).is_none());
        assert!(created(r#""type":"page","url":"devtools://devtools/x""#).is_none());
    }
}
