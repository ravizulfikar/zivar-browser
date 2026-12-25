use serde::{Deserialize, Serialize};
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadItem {
    pub id: u32,
    pub filename: String,
    pub url: String,
    pub path: String,
    /// One of the states in `downloads`: active, done, failed or canceled.
    pub state: String,
    #[serde(default)]
    pub received: u64,
    /// Zero when the size is not known.
    #[serde(default)]
    pub total: u64,
    /// Waits for the person to keep or discard a file that can harm the computer.
    #[serde(default, skip_deserializing)]
    pub needs_confirm: bool,
    #[serde(skip)]
    pub tab_id: u32,
    #[serde(skip)]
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

/// The network panel is easy to miss, so its button starts out in the toolbar.
fn default_toolbar_tools() -> Vec<String> {
    vec!["network".to_string()]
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
    pub network_panel_left: bool,
    #[serde(default = "default_network_panel_width")]
    pub network_panel_width: f64,
    /// Lets AI agents on this computer ask to use the browser.
    #[serde(default)]
    pub agent_access: bool,
    /// Tools pinned to the toolbar, by their id in chrome.html.
    #[serde(default = "default_toolbar_tools")]
    pub toolbar_tools: Vec<String>,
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
            network_panel_left: false,
            network_panel_width: default_network_panel_width(),
            agent_access: false,
            toolbar_tools: default_toolbar_tools(),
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
    #[serde(default = "default_containers")]
    pub containers: Vec<Container>,
    #[serde(default)]
    pub mock_rules: Vec<MockRule>,
    #[serde(default)]
    pub passkeys: Vec<PasskeyRecord>,
    /// Whether the question about importing from Chrome was answered.
    #[serde(default)]
    pub import_offered: bool,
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
            containers: default_containers(),
            mock_rules: Vec::new(),
            passkeys: Vec::new(),
            import_offered: false,
        }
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

pub fn container_data_dir(name: &str) -> PathBuf {
    let safe: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let folder = if safe.is_empty() { "default".to_string() } else { safe.to_ascii_lowercase() };
    let dir = app_data_dir().join("containers").join(folder);
    let _ = fs::create_dir_all(&dir);
    dir
}

/// WebView2 profile that holds a container's cookies and logins. Profile names only allow a few
/// ASCII characters and ignore case, so the hash keeps "Work", "work" and "Wörk" apart.
pub fn container_profile_name(name: &str) -> String {
    use sha2::{Digest, Sha256};
    let readable: String = name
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
    format!("container-{readable}-{hash}")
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

pub fn incognito_data_dir() -> PathBuf {
    let ts = now_secs();
    let dir = std::env::temp_dir().join(format!("rust-browser-incognito-{ts}"));
    let _ = fs::create_dir_all(&dir);
    dir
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
    if let Ok(content) = fs::read_to_string(&path) {
        if let Ok(parsed) = serde_json::from_str::<PersistedData>(&content) {
            return parsed;
        }
    }
    PersistedData::default()
}

pub fn save_data(data: &PersistedData) {
    let path = data_file_path();
    if let Ok(json) = serde_json::to_string_pretty(data) {
        // Writing beside the file first keeps the old data if the computer stops halfway.
        let unfinished = path.with_extension("json.tmp");
        if fs::write(&unfinished, json).is_ok() {
            let _ = fs::rename(&unfinished, &path);
        }
    }
}

pub fn record_history(data: &mut PersistedData, title: String, url: String) {
    if url.starts_with("rustbrowser://") || url.starts_with("about:") || url.starts_with("data:") {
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
            let profile = container_profile_name(name);
            assert_eq!(profile, container_profile_name(name));
            assert!(profile.len() <= 64, "{profile}");
            assert!(profile.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'), "{profile}");
        }
    }

    #[test]
    fn similar_container_names_get_separate_profiles() {
        let names = ["Work", "work", "Work 1", "Work_1", "Kerja é", "Kerja ü", "日本", "中国"];
        let profiles: std::collections::HashSet<String> = names
            .iter()
            .map(|n| container_profile_name(n).to_ascii_lowercase())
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
