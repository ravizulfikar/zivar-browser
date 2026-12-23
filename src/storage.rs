use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_HISTORY: usize = 500;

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
    pub status: String,
}

fn default_search_engine() -> String {
    "google".to_string()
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
    #[serde(default)]
    pub virtual_passkey_enabled: bool,
    #[serde(default = "default_true")]
    pub eco_ram_mode: bool,
    #[serde(default = "default_search_engine")]
    pub search_engine: String,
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
            virtual_passkey_enabled: false,
            eco_ram_mode: true,
            search_engine: default_search_engine(),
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
    pub session_tabs: Vec<String>,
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
}

impl Default for PersistedData {
    fn default() -> Self {
        Self {
            bookmarks: Vec::new(),
            history: Vec::new(),
            session_tabs: Vec::new(),
            settings: AppSettings::default(),
            userscripts: Vec::new(),
            workspaces: default_workspaces(),
            containers: default_containers(),
            mock_rules: Vec::new(),
            passkeys: Vec::new(),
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
#[cfg(any(target_os = "windows", test))]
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

pub fn downloads_dir() -> PathBuf {
    let base = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|_| app_data_dir());
    let dir = base.join("Downloads");
    let _ = fs::create_dir_all(&dir);
    dir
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
        let _ = fs::write(path, json);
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

#[cfg(test)]
mod tests {
    use super::*;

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
