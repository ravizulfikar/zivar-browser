//! Saving logins as the person signs in, and filling in logins and forms. `ui/fill.js` watches the
//! page. Pages can make up what it says, so the address always comes from the webview, and nothing
//! is saved, shown or filled in for another site than that one.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use url::{Host, Url};

use crate::vault::{self, VaultEntry};

pub const PAGE_JS: &str = include_str!("ui/fill.js");
/// How long after the page of a login has loaded it counts as a success, unless it asks again.
pub const SETTLES_IN: Duration = Duration::from_millis(1500);
/// A sign-in page that shows up this soon after the question means that the login failed.
const FAILS_WITHIN: Duration = Duration::from_secs(15);
/// What was typed before this is no longer about the page that shows now.
const FORGETS_AFTER: Duration = Duration::from_secs(180);
const LONGEST: usize = 1000;
const MAX_PROFILES: usize = 20;
const MAX_LISTED: usize = 50;

/// Whether there are details for forms. The suggestions of WebView2 would cover those of Zivar.
pub static HAS_PROFILES: AtomicBool = AtomicBool::new(false);

/// What a detail for forms can be, by its name in `ui/fill.js` and `pages.js`.
const KINDS: [&str; 11] = [
    "name", "email", "phone", "company", "street", "village", "district", "city", "province", "postal", "country",
];

/// Writes the details encrypted for this account on this computer, and reads them again.
pub mod stored {
    use super::Profile;
    use crate::connection::{protect, unprotect};
    use serde::{Deserialize, Deserializer, Serializer, ser::Error};

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Stored {
        Encrypted(String),
        /// From a trial build. The next save encrypts them.
        Plain(Vec<Profile>),
    }

    pub fn serialize<S: Serializer>(profiles: &[Profile], to: S) -> Result<S::Ok, S::Error> {
        if profiles.is_empty() {
            return to.serialize_str("");
        }
        let json = serde_json::to_string(profiles).map_err(S::Error::custom)?;
        // Empty when the system cannot encrypt. Then they are not kept at all.
        to.serialize_str(&protect(&json))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<Profile>, D::Error> {
        Ok(match Stored::deserialize(from)? {
            Stored::Encrypted(text) => serde_json::from_str(&unprotect(&text)).unwrap_or_default(),
            Stored::Plain(profiles) => profiles,
        })
    }
}

/// The details of a person for forms, such as their name and address.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    #[serde(default)]
    pub id: u32,
    pub values: BTreeMap<String, String>,
}

impl Profile {
    /// Leaves out what is empty or unknown. `None` when nothing is left.
    pub fn tidy(mut self) -> Option<Self> {
        self.values.retain(|kind, value| {
            *value = value.trim().chars().take(LONGEST).collect();
            KINDS.contains(&kind.as_str()) && !value.is_empty()
        });
        (!self.values.is_empty()).then_some(self)
    }

    /// Only what the form asks for. A page has no business with the rest.
    fn only(&self, kinds: &[String]) -> BTreeMap<&str, &str> {
        self.values.iter().filter(|(kind, _)| kinds.contains(kind)).map(|(k, v)| (k.as_str(), v.as_str())).collect()
    }
}

/// Adds a profile, or changes the one with its id. An empty one goes away.
pub fn save_profile(profiles: &mut Vec<Profile>, profile: Profile) {
    let id = profile.id;
    let at = profiles.iter().position(|p| p.id == id);
    match (profile.tidy(), at) {
        (Some(profile), Some(at)) => profiles[at] = profile,
        (Some(mut profile), None) if profiles.len() < MAX_PROFILES => {
            profile.id = profiles.iter().map(|p| p.id).max().unwrap_or(0) + 1;
            profiles.push(profile);
        }
        (None, Some(at)) => {
            profiles.remove(at);
        }
        _ => {}
    }
}

/// A website as far as logins are concerned.
#[derive(Debug, Clone, PartialEq)]
pub struct Site {
    pub host: String,
    pub origin: String,
    /// Nobody on the way can change the page: HTTPS, or a server on this computer.
    pub is_safe: bool,
}

impl Site {
    pub fn of(address: &str) -> Option<Self> {
        let url = Url::parse(address).ok().filter(|url| matches!(url.scheme(), "http" | "https"))?;
        let host = url.host_str()?.to_string();
        // Windows serves Zivar's own pages from there.
        if host.starts_with("rustbrowser.") {
            return None;
        }
        let is_local = match url.host()? {
            Host::Domain(name) => name == "localhost" || name.ends_with(".localhost") || name.ends_with(".test"),
            Host::Ipv4(ip) => ip.is_loopback(),
            Host::Ipv6(ip) => ip.is_loopback(),
        };
        let is_safe = url.scheme() == "https" || is_local;
        Some(Self { host, origin: url.origin().ascii_serialization(), is_safe })
    }
}

fn without_www(host: &str) -> &str {
    host.strip_prefix("www.").unwrap_or(host)
}

/// The host of a saved login. People can also type a whole address there.
fn saved_host(domain: &str) -> String {
    let domain = domain.trim();
    let address = if domain.contains("://") { domain.to_string() } else { format!("https://{domain}") };
    let host = Url::parse(&address).ok().and_then(|url| url.host_str().map(str::to_string));
    without_www(&host.unwrap_or_default()).to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Fit {
    Same,
    /// Saved for a site that this one belongs to, such as contoh.id for masuk.contoh.id.
    Above,
}

fn fit(domain: &str, host: &str) -> Option<Fit> {
    let (saved, host) = (saved_host(domain), without_www(host));
    if saved.is_empty() {
        None
    } else if saved == host {
        Some(Fit::Same)
    } else {
        let is_above = saved.contains('.') && host.strip_suffix(&saved).is_some_and(|rest| rest.ends_with('.'));
        is_above.then_some(Fit::Above)
    }
}

/// The logins for a site, those of exactly this site first.
pub fn logins<'a>(entries: &'a [VaultEntry], site: &Site) -> Vec<&'a VaultEntry> {
    let mut found: Vec<_> = entries.iter().filter_map(|e| Some((fit(&e.domain, &site.host)?, e))).collect();
    found.sort_by_key(|(fit, _)| *fit);
    found.into_iter().map(|(_, entry)| entry).collect()
}

/// Whether a login may go to this site. A password that lands on another one is given away.
pub fn belongs(entry: &VaultEntry, site: &Site) -> bool {
    fit(&entry.domain, &site.host).is_some()
}

/// The login to fill in without a question: the only one of exactly this site.
pub fn only_login<'a>(entries: &'a [VaultEntry], site: &Site) -> Option<&'a VaultEntry> {
    let mut same = entries.iter().filter(|e| fit(&e.domain, &site.host) == Some(Fit::Same));
    let first = same.next().filter(|_| site.is_safe)?;
    same.next().is_none().then_some(first)
}

/// The script that fills in a login. It does nothing if another page came in the meantime.
pub fn login_script(entry: &VaultEntry, site: &Site, by_itself: bool) -> String {
    let login = serde_json::json!({ "username": entry.username, "password": entry.password, "byItself": by_itself });
    on_site(site, &format!("login({login})"))
}

/// The script that fills in a form, with only the kinds of details that it has fields for.
pub fn profile_script(profile: &Profile, kinds: &[String], site: &Site) -> String {
    let values = serde_json::to_string(&profile.only(kinds)).unwrap_or_default();
    on_site(site, &format!("form({values})"))
}

fn on_site(site: &Site, call: &str) -> String {
    let origin = serde_json::to_string(&site.origin).unwrap_or_default();
    format!("if (location.origin === {origin} && window.__zivarFill) window.__zivarFill.{call};")
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FormKind {
    /// Asks for a password that the person has.
    Login,
    /// Asks only who it is. The password comes on the next page.
    User,
    /// Asks for a new password.
    New,
}

/// What `ui/fill.js` says about a page.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum PageEvent {
    /// The page shows a form for a login.
    Form { form: FormKind },
    /// The person sends such a form.
    Typed { form: FormKind, username: String, password: String },
    /// That form went away without another page.
    Done,
    /// The person clicked a field, or wants its list with the arrow key. `kinds` are the details
    /// that the form has fields for, and is empty for a login.
    Field { x: f64, y: f64, width: f64, height: f64, kinds: Vec<String>, by_key: bool },
    /// The list of the field is no longer wanted.
    Left,
}

/// The field that the list belongs to.
#[derive(Debug, Clone)]
pub struct Field {
    pub tab: u32,
    pub site: Site,
    pub kinds: Vec<String>,
    /// Where it is on the page: x, y, width and height.
    pub area: [f64; 4],
}

/// The list under a field, as the toolbar shows it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FieldCard<'a> {
    tab: u32,
    /// Where the field is in the window. Only Windows can draw the list over the page there.
    at: Option<[f64; 4]>,
    host: &'a str,
    /// The id, the name and the site of each login.
    logins: Vec<(u32, &'a str, &'a str)>,
    /// The ids of the profiles with something for this form.
    profiles: Vec<u32>,
    kinds: &'a [String],
    is_locked: bool,
    is_safe: bool,
}

impl Field {
    /// `None` when there is nothing to pick. `entries` is `None` while the vault is locked.
    pub fn card(&self, entries: Option<&[VaultEntry]>, profiles: &[Profile], page: (f64, f64), zoom: f64) -> Option<String> {
        let is_login = self.kinds.is_empty();
        let logins = entries.filter(|_| is_login).map(|entries| logins(entries, &self.site)).unwrap_or_default();
        let logins: Vec<_> = logins.into_iter().take(MAX_LISTED).map(|e| (e.id, e.username.as_str(), e.domain.as_str())).collect();
        let profiles: Vec<_> = profiles.iter().filter(|p| !p.only(&self.kinds).is_empty()).map(|p| p.id).collect();
        let is_locked = is_login && entries.is_none() && vault::vault_exists();
        if logins.is_empty() && profiles.is_empty() && !is_locked {
            return None;
        }
        let [x, y, width, height] = self.area.map(|side| side * zoom);
        let at = cfg!(target_os = "windows").then_some([page.0 + x, page.1 + y, width, height]);
        let host = without_www(&self.site.host);
        let card = FieldCard { tab: self.tab, at, host, logins, profiles, kinds: &self.kinds, is_locked, is_safe: self.site.is_safe };
        serde_json::to_string(&card).ok()
    }
}

#[derive(Debug)]
struct Typed {
    site: Site,
    form: FormKind,
    username: String,
    password: String,
    /// Another page began to load after it.
    has_left: bool,
    at: Instant,
}

/// A login that Zivar offers to save.
#[derive(Debug)]
pub struct Ask {
    pub id: u32,
    pub tab: u32,
    pub host: String,
    pub username: String,
    pub password: String,
    form: FormKind,
    since: Instant,
}

/// What to do with a login that the person typed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Change {
    /// It is saved like this already.
    Nothing,
    Add,
    /// The entry with this id gets the new password.
    Update(u32),
}

pub fn change(entries: &[VaultEntry], host: &str, username: &str, password: &str) -> Change {
    let same = || entries.iter().filter(|e| fit(&e.domain, host) == Some(Fit::Same));
    // Without a name, it may be any of them.
    if same().any(|e| e.password == password && (username.is_empty() || e.username.eq_ignore_ascii_case(username))) {
        return Change::Nothing;
    }
    let known = same().find(|e| !username.is_empty() && e.username.eq_ignore_ascii_case(username));
    known.map_or(Change::Add, |e| Change::Update(e.id))
}

/// Does what `change` says.
pub fn save(entries: &mut Vec<VaultEntry>, host: &str, username: &str, password: &str) -> Change {
    let what = change(entries, host, username, password);
    match what {
        Change::Nothing => {}
        Change::Update(id) => {
            if let Some(entry) = entries.iter_mut().find(|e| e.id == id) {
                entry.password = password.to_string();
            }
        }
        Change::Add => {
            let id = entries.iter().map(|e| e.id).max().unwrap_or(0) + 1;
            let (domain, username, password) = (without_www(host).to_string(), username.to_string(), password.to_string());
            entries.insert(0, VaultEntry { id, domain, username, password });
        }
    }
    what
}

/// The question about a login, as the toolbar shows it. It leaves out the password.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AskCard<'a> {
    id: u32,
    tab: u32,
    host: &'a str,
    username: &'a str,
    is_update: bool,
}

/// What is going on with logins in the tabs.
#[derive(Default)]
pub struct Logins {
    /// The tabs whose page asks for a login now.
    pub forms: HashMap<u32, (Site, FormKind)>,
    typed: HashMap<u32, Typed>,
    pub asks: Vec<Ask>,
    last_id: u32,
}

impl Logins {
    /// A form showed up. `true` when that took back a question, because the login failed.
    pub fn form(&mut self, tab: u32, site: Site, form: FormKind) -> bool {
        // The same form again means that the site did not take it.
        if self.typed.get(&tab).is_some_and(|t| t.form == form && t.site.host == site.host) {
            self.typed.remove(&tab);
        }
        let before = self.asks.len();
        self.asks.retain(|ask| ask.tab != tab || ask.form != form || ask.host != site.host || ask.since.elapsed() > FAILS_WITHIN);
        self.forms.insert(tab, (site, form));
        self.asks.len() != before
    }

    pub fn typed(&mut self, tab: u32, site: Site, form: FormKind, username: &str, password: &str) {
        let short = |text: &str| text.chars().take(LONGEST).collect::<String>();
        let mut username = short(username.trim());
        if username.is_empty() {
            // Many sites ask for the name and the password on two pages.
            let earlier = self.typed.get(&tab).filter(|t| t.at.elapsed() < FORGETS_AFTER);
            username = earlier.map(|t| t.username.clone()).unwrap_or_default();
        }
        let typed = Typed { site, form, username, password: short(password), has_left: false, at: Instant::now() };
        self.typed.insert(tab, typed);
    }

    /// The tab begins to load another page.
    pub fn leaves(&mut self, tab: u32) {
        self.forms.remove(&tab);
        if let Some(typed) = self.typed.get_mut(&tab) {
            typed.has_left = true;
        }
    }

    /// Whether to look, `SETTLES_IN` from now, if the login worked.
    pub fn waits(&self, tab: u32) -> bool {
        self.typed.get(&tab).is_some_and(|t| t.has_left && !t.password.is_empty())
    }

    /// The login worked. Gives the site, the name and the password.
    pub fn worked(&mut self, tab: u32) -> Option<Ask> {
        let typed = self.typed.remove(&tab).filter(|t| !t.password.is_empty() && t.at.elapsed() < FORGETS_AFTER)?;
        self.last_id += 1;
        let Typed { site, form, username, password, .. } = typed;
        Some(Ask { id: self.last_id, tab, host: site.host, username, password, form, since: Instant::now() })
    }

    /// Shows the question. A tab has one at most.
    pub fn ask(&mut self, ask: Ask) {
        self.asks.retain(|other| other.tab != ask.tab);
        self.asks.push(ask);
    }

    /// `true` when that took back a question.
    pub fn close(&mut self, tab: u32) -> bool {
        self.forms.remove(&tab);
        self.typed.remove(&tab);
        let before = self.asks.len();
        self.asks.retain(|ask| ask.tab != tab);
        self.asks.len() != before
    }

    /// The questions for the toolbar. `entries` is `None` while the vault is locked.
    pub fn cards(&self, entries: Option<&[VaultEntry]>) -> String {
        let cards: Vec<_> = self
            .asks
            .iter()
            .map(|ask| AskCard {
                id: ask.id,
                tab: ask.tab,
                host: without_www(&ask.host),
                username: &ask.username,
                is_update: entries.is_some_and(|e| matches!(change(e, &ask.host, &ask.username, &ask.password), Change::Update(_))),
            })
            .collect();
        serde_json::to_string(&cards).unwrap_or_else(|_| "[]".to_string())
    }
}

/// Hosts for which nobody wants to be asked again.
pub fn is_skipped(hosts: &[String], host: &str) -> bool {
    hosts.iter().any(|skipped| skipped == without_www(host))
}

pub fn skip(hosts: &mut Vec<String>, host: &str) {
    if !is_skipped(hosts, host) {
        hosts.push(without_www(host).to_string());
        hosts.sort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: u32, domain: &str, username: &str, password: &str) -> VaultEntry {
        VaultEntry { id, domain: domain.into(), username: username.into(), password: password.into() }
    }

    fn site(address: &str) -> Site {
        Site::of(address).unwrap()
    }

    #[test]
    fn logins_go_only_to_their_own_site() {
        let entries = [
            entry(1, "contoh.id", "budi", "a"),
            entry(2, "https://www.masuk.contoh.id/login", "sari", "b"),
            entry(3, "jahatcontoh.id", "x", "c"),
            entry(4, "", "y", "d"),
        ];
        let ids = |address: &str| logins(&entries, &site(address)).iter().map(|e| e.id).collect::<Vec<_>>();
        assert_eq!(ids("https://www.contoh.id/masuk"), [1]);
        assert_eq!(ids("https://masuk.contoh.id/"), [2, 1]);
        assert_eq!(ids("https://contoh.id.jahat.com/"), [0u32; 0]);
        assert_eq!(ids("https://jahatcontoh.id/"), [3]);
        assert_eq!(ids("https://id/"), [0u32; 0]);
        assert!(belongs(&entries[0], &site("https://masuk.contoh.id/")));
        assert!(!belongs(&entries[0], &site("https://jahatcontoh.id/")) && !belongs(&entries[3], &site("https://contoh.id/")));
    }

    #[test]
    fn only_a_clear_and_safe_case_is_filled_in_by_itself() {
        let one = [entry(1, "contoh.id", "budi", "a")];
        let two = [entry(1, "contoh.id", "budi", "a"), entry(2, "www.contoh.id", "sari", "b")];
        assert!(only_login(&one, &site("https://contoh.id/")).is_some());
        assert!(only_login(&two, &site("https://contoh.id/")).is_none());
        assert!(only_login(&one, &site("http://contoh.id/")).is_none());
        assert!(only_login(&one, &site("https://lain.contoh.id/")).is_none());
        for local in ["http://localhost:8000/", "http://127.0.0.1/", "http://toko.test/", "http://[::1]/"] {
            assert!(site(local).is_safe, "{local}");
        }
        for other in ["about:blank", "file:///C:/a.html", "http://rustbrowser.newtab/", "rustbrowser://newtab"] {
            assert_eq!(Site::of(other), None, "{other}");
        }
    }

    #[test]
    fn a_changed_password_replaces_the_old_one() {
        let mut entries = vec![entry(5, "contoh.id", "Budi", "lama")];
        assert_eq!(change(&entries, "www.contoh.id", "budi", "lama"), Change::Nothing);
        assert_eq!(change(&entries, "contoh.id", "", "lama"), Change::Nothing);
        assert_eq!(save(&mut entries, "contoh.id", "budi", "baru"), Change::Update(5));
        assert_eq!((entries.len(), entries[0].password.as_str()), (1, "baru"));
        assert_eq!(save(&mut entries, "www.contoh.id", "sari", "x"), Change::Add);
        assert_eq!((entries[0].id, entries[0].domain.as_str()), (6, "contoh.id"));
        // A login of the site above is another one.
        assert_eq!(change(&entries, "toko.contoh.id", "sari", "x"), Change::Add);
    }

    #[test]
    fn a_login_that_works_is_offered_and_a_wrong_one_is_not() {
        let mut logins = Logins::default();
        let page = site("https://contoh.id/masuk");
        logins.form(1, page.clone(), FormKind::Login);
        logins.typed(1, page.clone(), FormKind::Login, " budi ", "salah");
        assert!(!logins.waits(1), "the page is still there");
        logins.leaves(1);
        assert!(logins.waits(1));
        logins.form(1, page.clone(), FormKind::Login);
        assert!(!logins.waits(1) && logins.worked(1).is_none());

        logins.typed(1, page.clone(), FormKind::Login, "budi", "benar");
        logins.leaves(1);
        let ask = logins.worked(1).unwrap();
        assert_eq!((ask.host.as_str(), ask.username.as_str(), ask.password.as_str()), ("contoh.id", "budi", "benar"));
        logins.ask(ask);
        assert!(!logins.cards(None).contains("benar"));
        // The form comes back a little later after all.
        assert!(logins.form(1, page, FormKind::Login));
        assert!(logins.asks.is_empty());
    }

    #[test]
    fn a_name_from_the_page_before_belongs_to_the_password() {
        let mut logins = Logins::default();
        let page = site("https://contoh.id/masuk");
        logins.typed(1, page.clone(), FormKind::User, "budi@contoh.id", "");
        logins.leaves(1);
        assert!(!logins.waits(1));
        logins.form(1, page.clone(), FormKind::Login);
        logins.typed(1, page, FormKind::Login, "", "rahasia");
        logins.leaves(1);
        assert_eq!(logins.worked(1).unwrap().username, "budi@contoh.id");
    }

    #[test]
    fn after_signing_up_the_login_page_is_no_failure() {
        let mut logins = Logins::default();
        let page = site("https://contoh.id/daftar");
        logins.typed(1, page.clone(), FormKind::New, "budi", "baru");
        logins.leaves(1);
        logins.form(1, page, FormKind::Login);
        assert!(logins.waits(1));
        assert!(logins.close(1) == false && !logins.waits(1));
    }

    #[test]
    fn a_page_gets_only_the_details_it_asks_for() {
        let values = [("name", "Budi"), ("phone", " 0812 "), ("city", "  "), ("pin", "1234")];
        let values = values.into_iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let mut profiles = Vec::new();
        save_profile(&mut profiles, Profile { id: 0, values });
        assert_eq!(profiles[0].values.keys().collect::<Vec<_>>(), ["name", "phone"]);
        let script = profile_script(&profiles[0], &["phone".into(), "email".into()], &site("https://contoh.id/"));
        assert!(script.contains(r#"form({"phone":"0812"})"#) && script.contains(r#""https://contoh.id""#), "{script}");
        let id = profiles[0].id;
        save_profile(&mut profiles, Profile { id, values: BTreeMap::new() });
        assert!(profiles.is_empty());
    }

    #[test]
    fn sites_can_be_left_out() {
        let mut hosts = Vec::new();
        skip(&mut hosts, "www.contoh.id");
        skip(&mut hosts, "contoh.id");
        assert_eq!(hosts, ["contoh.id"]);
        assert!(is_skipped(&hosts, "www.contoh.id") && !is_skipped(&hosts, "lain.contoh.id"));
    }
}
