use crate::sealed;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::RwLock;
use std::time::{SystemTime, UNIX_EPOCH};

pub const MAX_HISTORY: usize = 500;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bookmark {
    pub title: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub title: String,
    pub url: String,
    pub timestamp: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadItem {
    pub id: u32,
    pub filename: String,
    pub url: String,
    pub path: String,
    /// One of the states in `downloads`.
    pub state: String,
    #[serde(default)]
    pub received: u64,
    /// Zero when the size is not known.
    #[serde(default)]
    pub total: u64,
    /// Waits for the person to keep or discard a file that can harm the computer.
    #[serde(default, skip_deserializing)]
    pub needs_confirm: bool,
    /// The page with the link, or empty.
    #[serde(default)]
    pub page: String,
    /// Whose sign-ins it uses, see `Data::jar`.
    #[serde(default)]
    pub jar: Option<String>,
    /// One of the kinds in `download_rules`.
    #[serde(default)]
    pub kind: String,
    /// Zivar's own engine takes care of it, so it can be paused.
    #[serde(default, skip_deserializing)]
    pub own: bool,
    #[serde(default)]
    pub resumable: bool,
    /// This kind of file can harm the computer, so its card says so.
    #[serde(default, skip_deserializing)]
    pub harmful: bool,
    /// yt-dlp gets it, see `video`.
    #[serde(default)]
    pub video: bool,
    /// Why it failed.
    #[serde(default)]
    pub error: String,
    /// Goes on with the next link to a file of the same size.
    #[serde(default, skip_deserializing)]
    pub awaits_link: bool,
    /// The checksum of the finished file: the method and the value.
    #[serde(default)]
    pub sum: Option<(String, String)>,
    /// Goes on by itself when Zivar opens the next time.
    #[serde(default)]
    pub goes_on: bool,
    /// When it was added, in seconds since 1970.
    #[serde(default)]
    pub added: u64,
    /// The tab that must stay open until it is over. Zero when no tab has to.
    #[serde(skip)]
    pub tab_id: u32,
    #[serde(default, skip_deserializing)]
    pub incognito: bool,
}

/// What it takes to open a tab again, after a restart or after closing it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionTab {
    pub url: String,
    pub title: String,
    pub pinned: bool,
    pub workspace: String,
    pub container: Option<String>,
    #[serde(default)]
    pub group: Option<crate::groups::TabGroup>,
    #[serde(default)]
    pub active: bool,
}

fn default_search_engine() -> String {
    "google".to_string()
}

fn default_home_url() -> String {
    crate::DEFAULT_HOME_URL.to_string()
}

fn default_network_panel_width() -> f64 {
    400.0
}

fn default_push_server() -> String {
    "wss://push.services.mozilla.com/".to_string()
}

/// The push server for what a person filled in. `None` when that cannot be one.
pub fn push_server(typed: &str) -> Option<String> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Some(default_push_server());
    }
    let url = url::Url::parse(typed).ok()?;
    // Messages may only travel unencrypted when they stay on this computer.
    let is_here = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    (url.scheme() == "wss" || url.scheme() == "ws" && is_here).then(|| url.to_string())
}

/// The network panel is easy to miss, so its button starts out in the toolbar.
fn default_toolbar_tools() -> Vec<String> {
    vec!["network".to_string()]
}

fn default_language() -> String {
    "system".to_string()
}

fn default_startup() -> String {
    "home".to_string()
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub theme: String,
    pub sidebar_mode: bool,
    pub sidebar_collapsed: bool,
    pub adblock_enabled: bool,
    pub user_agent: String,
    #[serde(default)]
    pub force_dark_mode: bool,
    #[serde(default)]
    pub show_bookmarks_bar: bool,
    #[serde(default = "default_true")]
    pub notifications_enabled: bool,
    /// Receives web push messages for Zivar. Any server that speaks Mozilla's protocol works.
    #[serde(default = "default_push_server")]
    pub push_server: String,
    #[serde(default)]
    pub virtual_passkey_enabled: bool,
    #[serde(default = "default_true")]
    pub eco_ram_mode: bool,
    #[serde(default = "default_search_engine")]
    pub search_engine: String,
    #[serde(default = "default_home_url")]
    pub home_url: String,
    /// "home" opens the home page, "restore" brings back the tabs of the last session.
    #[serde(default = "default_startup")]
    pub startup: String,
    #[serde(default = "default_true")]
    pub block_popups: bool,
    /// Empty for the system's own Downloads folder.
    #[serde(default)]
    pub download_dir: String,
    #[serde(default)]
    pub downloads: crate::download_rules::DownloadSettings,
    /// The person knows that downloads go on after the window is closed.
    #[serde(default)]
    pub background_told: bool,
    #[serde(default)]
    pub network_panel_left: bool,
    #[serde(default = "default_network_panel_width")]
    pub network_panel_width: f64,
    /// Lets AI agents on this computer ask to use the browser.
    #[serde(default)]
    pub agent_access: bool,
    /// Tools pinned to the toolbar, by their id in chrome.html.
    #[serde(default = "default_toolbar_tools")]
    pub toolbar_tools: Vec<String>,
    /// The DNS server and the proxy. They count after a restart, see `connection::in_use`.
    #[serde(default)]
    pub connection: crate::connection::Connection,
    /// Asks to save a login after the person signed in.
    #[serde(default = "default_true")]
    pub offer_passwords: bool,
    /// Fills in a login as soon as its page opens. Otherwise it waits for a click on the field.
    #[serde(default = "default_true")]
    pub fill_passwords: bool,
    /// Of Zivar's own texts: "en", "id", or "system" for the one of the computer.
    #[serde(default = "default_language")]
    pub language: String,
    /// The language into which the person had a page translated last. Empty until then.
    #[serde(default)]
    pub translate_to: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: "dark".to_string(),
            sidebar_mode: false,
            sidebar_collapsed: false,
            adblock_enabled: true,
            user_agent: String::new(),
            force_dark_mode: false,
            show_bookmarks_bar: false,
            notifications_enabled: true,
            push_server: default_push_server(),
            virtual_passkey_enabled: false,
            eco_ram_mode: true,
            search_engine: default_search_engine(),
            home_url: default_home_url(),
            startup: default_startup(),
            block_popups: true,
            download_dir: String::new(),
            downloads: Default::default(),
            background_told: false,
            network_panel_left: false,
            network_panel_width: default_network_panel_width(),
            agent_access: false,
            toolbar_tools: default_toolbar_tools(),
            connection: Default::default(),
            offer_passwords: true,
            fill_passwords: true,
            language: default_language(),
            translate_to: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Userscript {
    pub id: u32,
    pub domain: String,
    pub kind: String,
    pub code: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MockRule {
    pub id: u32,
    pub url_pattern: String,
    pub header_key: String,
    pub header_val: String,
    pub mock_status: u16,
    pub mock_body: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PasskeyRecord {
    pub id: u32,
    pub rp_id: String,
    pub rp_name: String,
    pub user_name: String,
    pub credential_id: String,
    pub public_key_jwk: String,
    pub private_key_jwk: String,
    pub sign_count: u32,
    pub created_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Container {
    pub name: String,
    pub color: String,
}

fn default_containers() -> Vec<Container> {
    vec![
        Container { name: "Personal".to_string(), color: "#33b5e5".to_string() },
        Container { name: "Work".to_string(), color: "#0099cc".to_string() },
        Container { name: "Shopping".to_string(), color: "#22c55e".to_string() },
        Container { name: "Banking".to_string(), color: "#ef4444".to_string() },
    ]
}

fn default_workspaces() -> Vec<String> {
    vec![
        "Default".to_string(),
        "Dev".to_string(),
        "Personal".to_string(),
    ]
}

/// What starts the name of a workspace's jar, so that no container has the same one.
const WORKSPACE_JAR: &str = "workspace/";

pub const WORKSPACE_COLORS: [&str; 8] = [
    "#33b5e5", "#3fb97a", "#9b7bea", "#e8914a", "#e0679b", "#2fb3a6", "#e05a5a", "#7f8fa3",
];

/// What belongs to a workspace besides its name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceInfo {
    /// Where the cookies and sign-ins of its tabs are kept. The first workspace has none, because
    /// it uses the browser's own profile. It stays the same when the workspace gets another name.
    pub jar: Option<String>,
    pub color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedData {
    #[serde(default)]
    pub bookmarks: Vec<Bookmark>,
    #[serde(default)]
    pub history: Vec<HistoryEntry>,
    #[serde(default)]
    pub session: Vec<SessionTab>,
    #[serde(default)]
    pub downloads: Vec<DownloadItem>,
    #[serde(default)]
    pub settings: AppSettings,
    #[serde(default)]
    pub userscripts: Vec<Userscript>,
    #[serde(default = "default_workspaces")]
    pub workspaces: Vec<String>,
    /// By the name of the workspace. Separate from the names, so older versions can read them.
    #[serde(default)]
    pub workspace_info: BTreeMap<String, WorkspaceInfo>,
    #[serde(default = "default_containers")]
    pub containers: Vec<Container>,
    #[serde(default)]
    pub mock_rules: Vec<MockRule>,
    #[serde(default)]
    pub passkeys: Vec<PasskeyRecord>,
    /// Whether the question about importing from Chrome was answered.
    #[serde(default)]
    pub import_offered: bool,
    /// Details that Zivar fills in on forms. Encrypted in the file.
    #[serde(default, with = "crate::fill::stored")]
    pub profiles: Vec<crate::fill::Profile>,
    /// Hosts whose logins are not to be saved.
    #[serde(default)]
    pub never_save: Vec<String>,
}

impl Default for PersistedData {
    fn default() -> Self {
        Self {
            bookmarks: Vec::new(),
            history: Vec::new(),
            session: Vec::new(),
            downloads: Vec::new(),
            settings: AppSettings::default(),
            userscripts: Vec::new(),
            workspaces: default_workspaces(),
            workspace_info: BTreeMap::new(),
            containers: default_containers(),
            mock_rules: Vec::new(),
            passkeys: Vec::new(),
            import_offered: false,
            profiles: Vec::new(),
            never_save: Vec::new(),
        }
    }
}

impl PersistedData {
    /// Gives every workspace its jar and color. Data from before they existed has only names.
    pub fn complete_workspaces(&mut self) {
        self.workspaces.retain(|name| !name.is_empty());
        if self.workspaces.is_empty() {
            self.workspaces = default_workspaces();
        }
        let names = self.workspaces.clone();
        self.workspace_info.retain(|name, _| names.contains(name));
        let has_main = self.workspace_info.values().any(|info| info.jar.is_none());
        let main = names.iter().find(|name| *name == "Default").unwrap_or(&names[0]);
        for name in &names {
            if !self.workspace_info.contains_key(name) {
                let is_main = !has_main && name == main;
                let jar = (!is_main).then(|| format!("{WORKSPACE_JAR}{name}"));
                let color = self.unused_color();
                self.workspace_info.insert(name.clone(), WorkspaceInfo { jar, color });
            }
        }
        let first = &names[0];
        for tab in self.session.iter_mut().filter(|tab| !names.contains(&tab.workspace)) {
            tab.workspace.clone_from(first);
        }
    }

    fn unused_color(&self) -> String {
        let used = |color: &&str| self.workspace_info.values().any(|info| info.color == **color);
        let next = WORKSPACE_COLORS.iter().find(|color| !used(color));
        next.unwrap_or(&WORKSPACE_COLORS[self.workspaces.len() % WORKSPACE_COLORS.len()]).to_string()
    }

    /// Where a tab keeps its cookies and sign-ins: with its container, or else its workspace.
    pub fn jar(&self, container: Option<&str>, workspace: &str) -> Option<String> {
        match container {
            Some(container) => Some(container.to_string()),
            None => self.workspace_info.get(workspace)?.jar.clone(),
        }
    }

    pub fn workspace_with_jar(&self, jar: Option<&str>) -> Option<&String> {
        self.workspaces
            .iter()
            .find(|name| self.workspace_info.get(*name).is_some_and(|w| w.jar.as_deref() == jar))
    }

    /// `false` when the name is empty or taken.
    pub fn add_workspace(&mut self, name: &str) -> bool {
        if name.is_empty() || self.workspaces.iter().any(|w| w == name) {
            return false;
        }
        // The time keeps it apart from a deleted workspace of the same name.
        let jar = Some(format!("{WORKSPACE_JAR}{name}/{:x}", now_secs()));
        let color = self.unused_color();
        self.workspaces.push(name.to_string());
        self.workspace_info.insert(name.to_string(), WorkspaceInfo { jar, color });
        true
    }

    /// Changes the name and color. `false` when there is no such workspace or the name is taken.
    pub fn edit_workspace(&mut self, name: &str, new_name: &str, color: &str) -> bool {
        let taken = new_name != name && self.workspaces.iter().any(|w| w == new_name);
        let Some(at) = self.workspaces.iter().position(|w| w == name) else { return false };
        if new_name.is_empty() || taken {
            return false;
        }
        let Some(mut info) = self.workspace_info.remove(name) else { return false };
        if WORKSPACE_COLORS.contains(&color) {
            info.color = color.to_string();
        }
        self.workspaces[at] = new_name.to_string();
        self.workspace_info.insert(new_name.to_string(), info);
        true
    }

    /// Whether the name can be that of a container.
    pub fn is_container_name_free(&self, name: &str) -> bool {
        !name.is_empty()
            && !name.starts_with(WORKSPACE_JAR)
            && !self.containers.iter().any(|c| c.name == name)
    }
}

pub fn app_data_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    if let Ok(appdata) = std::env::var("APPDATA") {
        let dir = PathBuf::from(appdata).join("RustBrowser");
        let _ = fs::create_dir_all(&dir);
        return dir;
    }
    #[cfg(target_os = "macos")]
    if let Ok(home) = std::env::var("HOME") {
        let dir = PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("ZivarBrowser");
        let _ = fs::create_dir_all(&dir);
        return dir;
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
            let dir = PathBuf::from(xdg).join("zivar-browser");
            let _ = fs::create_dir_all(&dir);
            return dir;
        }
        if let Ok(home) = std::env::var("HOME") {
            let dir = PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("zivar-browser");
            let _ = fs::create_dir_all(&dir);
            return dir;
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        let dir = PathBuf::from(home).join(".zivar-browser");
        let _ = fs::create_dir_all(&dir);
        return dir;
    }
    PathBuf::from(".")
}

fn data_file_path() -> PathBuf {
    let dir = app_data_dir();
    if dir.as_os_str() == "." {
        PathBuf::from(".rust-browser-data.json")
    } else {
        dir.join("data.json")
    }
}

pub fn normal_data_dir() -> PathBuf {
    let dir = app_data_dir().join("profile-default");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn jar_data_dir(name: &str) -> PathBuf {
    let safe: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let folder = if safe.is_empty() { "default".to_string() } else { safe.to_ascii_lowercase() };
    let dir = app_data_dir().join("containers").join(folder);
    let _ = fs::create_dir_all(&dir);
    dir
}

/// WebView2 profile that holds a jar's cookies and logins. Profile names only allow a few ASCII
/// characters and ignore case, so the hash keeps "Work", "work" and "Wörk" apart.
pub fn jar_profile_name(name: &str) -> String {
    use sha2::{Digest, Sha256};
    let (kind, short) = match name.strip_prefix(WORKSPACE_JAR) {
        Some(rest) => ("workspace", rest),
        None => ("container", name),
    };
    let readable: String = short
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(24)
        .collect::<String>()
        .to_ascii_lowercase();
    let hash: String = Sha256::digest(name.as_bytes())
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("{kind}-{readable}-{hash}")
}

/// Every WebView2 Runtime from version 110 on has profiles; they arrived shortly before it.
#[cfg(any(target_os = "windows", test))]
pub fn runtime_supports_profiles(version: &str) -> bool {
    version
        .split('.')
        .next()
        .and_then(|major| major.parse::<u32>().ok())
        .is_some_and(|major| major >= 110)
}

const INCOGNITO_FOLDER: &str = "rust-browser-incognito-";

/// A new folder for the incognito tabs of this Zivar, which is in use for as long as it runs. The
/// engine keeps what people do there in memory, but it cannot do without a folder.
pub fn incognito_data_dir() -> PathBuf {
    static LOCK: std::sync::OnceLock<Option<fs::File>> = std::sync::OnceLock::new();
    let dir = std::env::temp_dir().join(format!("{INCOGNITO_FOLDER}{}-{}", now_secs(), std::process::id()));
    let _ = fs::create_dir_all(&dir);
    LOCK.get_or_init(|| fs::File::create(dir.join("lock")).ok().filter(|file| file.try_lock().is_ok()));
    dir
}

/// Deletes the incognito folders of every Zivar that no longer runs.
pub fn clean_up_incognito() {
    clean_up_incognito_in(&std::env::temp_dir());
}

fn clean_up_incognito_in(temp: &std::path::Path) {
    const DAY: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);
    for entry in fs::read_dir(temp).into_iter().flatten().flatten() {
        let is_ours = entry.file_name().to_string_lossy().starts_with(INCOGNITO_FOLDER);
        // A link could lead anywhere, and this never made one.
        if !is_ours || !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let dir = entry.path();
        let is_over = match fs::File::open(dir.join("lock")) {
            Ok(lock) => lock.try_lock().is_ok(),
            // Up to version 1.0.0 there was no lock. The engine holds its own while tabs are open.
            Err(_) => {
                #[cfg(target_os = "windows")]
                let is_free = crate::connection::wait_until_free(&dir, std::time::Duration::ZERO);
                #[cfg(not(target_os = "windows"))]
                let is_free = true;
                let age = entry.metadata().and_then(|about| about.modified()).ok().and_then(|at| at.elapsed().ok());
                is_free && age.is_some_and(|age| age > DAY)
            }
        };
        if is_over {
            let _ = fs::remove_dir_all(&dir);
        }
    }
}

static CHOSEN_DOWNLOAD_DIR: RwLock<String> = RwLock::new(String::new());

/// Sets the folder picked in the settings. An empty one goes back to the system's folder.
pub fn set_downloads_dir(dir: &str) {
    if let Ok(mut chosen) = CHOSEN_DOWNLOAD_DIR.write() {
        *chosen = dir.to_string();
    }
}

pub fn downloads_dir() -> PathBuf {
    let chosen = CHOSEN_DOWNLOAD_DIR.read().map(|dir| dir.clone()).unwrap_or_default();
    // A removed drive or folder must not make downloads fail.
    if !chosen.is_empty() && PathBuf::from(&chosen).is_dir() {
        return PathBuf::from(chosen);
    }
    let dir = system_downloads_dir().unwrap_or_else(|| {
        std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(|_| app_data_dir())
            .join("Downloads")
    });
    let _ = fs::create_dir_all(&dir);
    dir
}

/// The Downloads folder as Windows knows it, which people can move to another drive.
#[cfg(target_os = "windows")]
fn system_downloads_dir() -> Option<PathBuf> {
    use windows::Win32::UI::Shell::{FOLDERID_Downloads, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    let path = unsafe { SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None) }.ok()?;
    Some(PathBuf::from(webview2_com::take_pwstr(path)))
}

#[cfg(not(target_os = "windows"))]
fn system_downloads_dir() -> Option<PathBuf> {
    None
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn load_data() -> PersistedData {
    let path = data_file_path();
    let Some(content) = sealed::read(&path) else { return PersistedData::default() };
    serde_json::from_slice(&content).unwrap_or_else(|_| {
        // The next save would replace it, and a person may still be able to repair it.
        sealed::set_aside(&path);
        PersistedData::default()
    })
}

pub fn save_data(data: &PersistedData) {
    let path = data_file_path();
    if let Ok(json) = serde_json::to_vec(data) {
        let _ = sealed::write(&path, &json);
    }
}

pub fn record_history(data: &mut PersistedData, title: String, url: String) {
    let skipped = ["rustbrowser://", "about:", "data:"];
    if crate::pages::is_own(&url) || skipped.iter().any(|start| url.starts_with(start)) {
        return;
    }
    if let Some(last) = data.history.first() {
        if last.url == url {
            return;
        }
    }
    data.history.insert(
        0,
        HistoryEntry {
            title,
            url,
            timestamp: now_secs(),
        },
    );
    if data.history.len() > MAX_HISTORY {
        data.history.truncate(MAX_HISTORY);
    }
}

/// Fills in the title of the newest visit to `url`, which is known only after the page loads.
pub fn set_history_title(data: &mut PersistedData, url: &str, title: &str) -> bool {
    match data.history.iter_mut().take(20).find(|h| h.url == url) {
        Some(entry) if entry.title != title => {
            entry.title = title.to_string();
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_push_server_has_to_be_encrypted() {
        assert_eq!(push_server(" ").unwrap(), default_push_server());
        assert_eq!(push_server("wss://push.a.id/").unwrap(), "wss://push.a.id/");
        assert_eq!(push_server("ws://localhost:8080/").unwrap(), "ws://localhost:8080/");
        assert_eq!(push_server("ws://push.a.id/"), None);
        assert_eq!(push_server("push.a.id"), None);
    }

    #[test]
    fn data_from_older_versions_still_loads() {
        let old = r##"{"bookmarks":[{"title":"A","url":"https://a.id/"}],"history":[],
            "sessionTabs":["https://a.id/"],"settings":{"theme":"dark","sidebarMode":false,
            "sidebarCollapsed":false,"adblockEnabled":true,"userAgent":""}}"##;
        let data: PersistedData = serde_json::from_str(old).unwrap();
        assert_eq!(data.bookmarks.len(), 1);
        assert_eq!(data.settings.startup, "home");
        assert!(data.settings.block_popups);
        assert!(!data.settings.agent_access);
        assert_eq!(data.settings.toolbar_tools, ["network"]);
        assert!(data.session.is_empty() && data.downloads.is_empty());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn form_details_are_never_readable_in_the_file() {
        let details = r#"{"profiles":[{"id":1,"values":{"name":"Budi Santoso"}}]}"#;
        // This is how builds before 1.1 wrote them.
        let data: PersistedData = serde_json::from_str(details).unwrap();
        assert_eq!(data.profiles[0].values["name"], "Budi Santoso");
        let saved = serde_json::to_string(&data).unwrap();
        assert!(!saved.contains("Budi"));
        let again: PersistedData = serde_json::from_str(&saved).unwrap();
        assert_eq!(again.profiles, data.profiles);
        // Another account cannot read them. Everything else still loads.
        let foreign = r#"{"profiles":"AAAA","neverSave":["a.id"]}"#;
        let data: PersistedData = serde_json::from_str(foreign).unwrap();
        assert!(data.profiles.is_empty() && data.never_save == ["a.id"]);
    }

    #[test]
    fn saved_tabs_keep_their_group_and_old_ones_have_none() {
        let old = r#"{"url":"https://a.id/","title":"A","pinned":false,"workspace":"Default",
            "container":null}"#;
        let mut tab: SessionTab = serde_json::from_str(old).unwrap();
        assert_eq!(tab.group, None);
        tab.group = Some(crate::groups::TabGroup::new(7, &[]));
        let saved = serde_json::to_string(&tab).unwrap();
        assert_eq!(serde_json::from_str::<SessionTab>(&saved).unwrap(), tab);
    }

    #[test]
    fn every_workspace_has_its_own_jar() {
        let mut data = PersistedData::default();
        data.complete_workspaces();
        assert_eq!(data.jar(None, "Default"), None);
        let jars: std::collections::HashSet<_> =
            data.workspaces.iter().map(|name| data.jar(None, name)).collect();
        assert_eq!(jars.len(), data.workspaces.len());
        // A container keeps its sign-ins in every workspace, also when it has the same name.
        data.workspaces.push("Work".to_string());
        data.complete_workspaces();
        assert_eq!(data.jar(Some("Work"), "Default"), data.jar(Some("Work"), "Work"));
        assert_ne!(data.jar(Some("Work"), "Work"), data.jar(None, "Work"));
        assert!(!data.is_container_name_free("workspace/Work"));
    }

    #[test]
    fn a_renamed_workspace_keeps_its_jar_and_a_new_one_gets_another() {
        let mut data = PersistedData::default();
        data.complete_workspaces();
        assert!(data.add_workspace("Client"));
        assert!(!data.add_workspace("Client") && !data.add_workspace(""));
        let jar = data.jar(None, "Client");
        assert!(!data.edit_workspace("Client", "Default", WORKSPACE_COLORS[1]));
        assert!(data.edit_workspace("Client", "Client B", WORKSPACE_COLORS[1]));
        assert_eq!(data.jar(None, "Client B"), jar);
        assert_eq!(data.workspace_with_jar(jar.as_deref()).unwrap(), "Client B");
        assert_eq!(data.workspace_info["Client B"].color, WORKSPACE_COLORS[1]);
        // Renaming the first workspace does not make another one the first.
        assert!(data.edit_workspace("Default", "Home", "no color"));
        data.complete_workspaces();
        assert_eq!(data.jar(None, "Home"), None);
        assert_eq!(data.workspace_info.values().filter(|w| w.jar.is_none()).count(), 1);
    }

    #[test]
    fn only_incognito_folders_that_are_over_go_away() {
        let temp = std::env::temp_dir().join(format!("zivar-incognito-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        let make = |name: &str| {
            fs::create_dir_all(temp.join(name).join("EBWebView")).unwrap();
            fs::File::create(temp.join(name).join("lock")).unwrap()
        };
        let running = make("rust-browser-incognito-1-1");
        running.try_lock().unwrap();
        drop(make("rust-browser-incognito-2-2"));
        drop(make("milik-orang-lain"));
        fs::create_dir_all(temp.join("rust-browser-incognito-3")).unwrap();
        clean_up_incognito_in(&temp);
        let mut left: Vec<_> = fs::read_dir(&temp).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
        left.sort();
        // The last one has no lock and is new, so an earlier version may be using it.
        assert_eq!(left, ["milik-orang-lain", "rust-browser-incognito-1-1", "rust-browser-incognito-3"]);
    }

    #[test]
    fn history_title_goes_to_its_own_page() {
        let mut data = PersistedData::default();
        record_history(&mut data, String::new(), "https://a.id/".into());
        record_history(&mut data, String::new(), "https://b.id/".into());
        assert!(set_history_title(&mut data, "https://a.id/", "A"));
        assert!(!set_history_title(&mut data, "https://a.id/", "A"));
        assert_eq!(data.history[0].title, "");
        assert_eq!(data.history[1].title, "A");
    }

    #[test]
    fn container_profile_names_are_valid_and_stable() {
        for name in ["Work", "Klien A / B", "日本語", "", &"x".repeat(200)] {
            let profile = jar_profile_name(name);
            assert_eq!(profile, jar_profile_name(name));
            assert!(profile.len() <= 64, "{profile}");
            assert!(profile.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'), "{profile}");
        }
    }

    #[test]
    fn similar_container_names_get_separate_profiles() {
        let names = ["Work", "work", "Work 1", "Work_1", "Kerja é", "Kerja ü", "日本", "中国"];
        let profiles: std::collections::HashSet<String> = names
            .iter()
            .map(|n| jar_profile_name(n).to_ascii_lowercase())
            .collect();
        assert_eq!(profiles.len(), names.len());
    }

    #[test]
    fn profiles_need_a_recent_runtime() {
        assert!(runtime_supports_profiles("143.0.3650.96"));
        assert!(!runtime_supports_profiles("101.0.1210.39"));
        assert!(!runtime_supports_profiles("unknown"));
    }
}
