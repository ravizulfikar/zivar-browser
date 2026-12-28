use crate::storage::{self, Bookmark, HistoryEntry, PersistedData};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Seconds between 1601, where Chromium starts counting, and 1970.
const CHROMIUM_EPOCH_OFFSET: i64 = 11_644_473_600;

/// Where a browser keeps bookmarks. The second file belongs to the signed-in account.
const BOOKMARK_FILES: [&str; 2] = ["Bookmarks", "AccountBookmarks"];

/// What was read from another browser, before it is added to Zivar.
#[derive(Debug, Default)]
pub struct Imported {
    pub browser: &'static str,
    pub bookmarks: Vec<Bookmark>,
    pub history: Vec<HistoryEntry>,
    /// The history was asked for but could not be read.
    pub history_failed: bool,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    pub browser: &'static str,
    pub bookmarks_added: usize,
    pub history_added: usize,
    pub history_failed: bool,
}

/// What another browser has to offer, for the question shown before importing.
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportOffer {
    pub browser: String,
    pub label: &'static str,
    pub profiles: Vec<ProfileOffer>,
    /// How many pages still fit in Zivar's history.
    pub history_room: usize,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileOffer {
    /// Folder name inside the browser's data folder.
    pub dir: String,
    pub name: String,
    pub bookmarks: usize,
}

fn chromium_label(browser: &str) -> &'static str {
    match browser {
        "edge" => "Microsoft Edge",
        "brave" => "Brave",
        _ => "Google Chrome",
    }
}

/// The folder that holds all profiles of a Chromium browser.
fn chromium_user_data(browser: &str) -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let base = PathBuf::from(std::env::var("LOCALAPPDATA").ok()?);
        Some(match browser {
            "edge" => base.join("Microsoft").join("Edge").join("User Data"),
            "brave" => base.join("BraveSoftware").join("Brave-Browser").join("User Data"),
            _ => base.join("Google").join("Chrome").join("User Data"),
        })
    }
    #[cfg(target_os = "macos")]
    {
        let base = PathBuf::from(std::env::var("HOME").ok()?)
            .join("Library")
            .join("Application Support");
        Some(match browser {
            "edge" => base.join("Microsoft Edge"),
            "brave" => base.join("BraveSoftware").join("Brave-Browser"),
            _ => base.join("Google").join("Chrome"),
        })
    }
    #[cfg(target_os = "linux")]
    {
        let base = PathBuf::from(std::env::var("HOME").ok()?).join(".config");
        Some(match browser {
            "edge" => base.join("microsoft-edge"),
            "brave" => base.join("BraveSoftware").join("Brave-Browser"),
            _ if !base.join("google-chrome").exists() => base.join("chromium"),
            _ => base.join("google-chrome"),
        })
    }
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

/// The profiles under `root` that have something to import, the last used one first.
fn chromium_profiles(root: &Path) -> Vec<ProfileOffer> {
    let state = read_json(&root.join("Local State")).unwrap_or_default();
    let mut found: Vec<(String, String)> = state["profile"]["info_cache"]
        .as_object()
        .map(|cache| {
            cache
                .iter()
                .map(|(dir, info)| (dir.clone(), info["name"].as_str().unwrap_or(dir).to_string()))
                .collect()
        })
        .unwrap_or_default();
    if found.is_empty() {
        found.push(("Default".to_string(), "Default".to_string()));
    }
    let last_used = state["profile"]["last_used"].as_str().unwrap_or("Default");
    found.sort_by_key(|(dir, _)| dir != last_used);
    found
        .into_iter()
        // The names come from a file, so make sure they stay inside the data folder.
        .filter(|(dir, _)| !dir.contains(['/', '\\', ':']) && dir != "..")
        .filter(|(dir, _)| {
            let path = root.join(dir);
            path.join("History").is_file() || BOOKMARK_FILES.iter().any(|f| path.join(f).is_file())
        })
        .map(|(dir, name)| {
            let bookmarks = chromium_bookmarks(&root.join(&dir)).len();
            ProfileOffer { dir, name, bookmarks }
        })
        .collect()
}

fn history_room(data: &PersistedData) -> usize {
    storage::MAX_HISTORY.saturating_sub(data.history.len())
}

/// What can be imported from a Chromium browser, or nothing when it is not on this computer.
pub fn offer(browser: &str, data: &PersistedData) -> Option<ImportOffer> {
    let profiles = chromium_profiles(&chromium_user_data(browser)?);
    (!profiles.is_empty()).then(|| ImportOffer {
        browser: browser.to_string(),
        label: chromium_label(browser),
        profiles,
        history_room: history_room(data),
    })
}

fn firefox_profiles_root() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    if let Ok(appdata) = std::env::var("APPDATA") {
        return Some(PathBuf::from(appdata).join("Mozilla").join("Firefox").join("Profiles"));
    }
    #[cfg(target_os = "macos")]
    if let Ok(home) = std::env::var("HOME") {
        return Some(
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("Firefox")
                .join("Profiles"),
        );
    }
    #[cfg(target_os = "linux")]
    if let Ok(home) = std::env::var("HOME") {
        return Some(PathBuf::from(home).join(".mozilla").join("firefox"));
    }
    None
}

fn collect_chromium_bookmarks(node: &Value, out: &mut Vec<(String, String)>) {
    if let Some(obj) = node.as_object() {
        if obj.get("type").and_then(|v| v.as_str()) == Some("url") {
            if let Some(url) = obj.get("url").and_then(|v| v.as_str()) {
                if url.starts_with("http://") || url.starts_with("https://") {
                    let title = obj
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or(url)
                        .to_string();
                    out.push((title, url.to_string()));
                }
            }
        }
        if let Some(children) = obj.get("children").and_then(|v| v.as_array()) {
            for child in children {
                collect_chromium_bookmarks(child, out);
            }
        }
    }
}

fn collect_firefox_bookmarks(node: &Value, out: &mut Vec<(String, String)>) {
    if let Some(obj) = node.as_object() {
        if let Some(uri) = obj.get("uri").and_then(|v| v.as_str()) {
            if uri.starts_with("http://") || uri.starts_with("https://") {
                let title = obj
                    .get("title")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(uri)
                    .to_string();
                out.push((title, uri.to_string()));
            }
        }
        if let Some(children) = obj.get("children").and_then(|v| v.as_array()) {
            for child in children {
                collect_firefox_bookmarks(child, out);
            }
        }
    }
}

/// Pure-Rust Mozilla `mozLz40\0` (LZ4 block) decompressor for Firefox bookmarkbackups & sessionstore.
fn decompress_mozlz4(raw: &[u8]) -> Result<Vec<u8>, String> {
    if raw.len() < 12 || &raw[0..8] != b"mozLz40\0" {
        return Err("Not a valid mozLz40 file".to_string());
    }
    let expected_len = u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]) as usize;
    if expected_len > 64 * 1024 * 1024 {
        return Err("mozLz40 payload too large".to_string());
    }
    let src = &raw[12..];
    let mut out = Vec::with_capacity(expected_len);
    let mut i = 0usize;

    while i < src.len() {
        let token = src[i] as usize;
        i += 1;

        let mut lit_len = token >> 4;
        if lit_len == 15 {
            while i < src.len() {
                let b = src[i] as usize;
                i += 1;
                lit_len += b;
                if b != 255 {
                    break;
                }
            }
        }
        if i + lit_len > src.len() {
            return Err("Truncated LZ4 literal".to_string());
        }
        out.extend_from_slice(&src[i..i + lit_len]);
        i += lit_len;

        if i >= src.len() {
            break;
        }
        if i + 2 > src.len() {
            return Err("Truncated LZ4 offset".to_string());
        }
        let offset = u16::from_le_bytes([src[i], src[i + 1]]) as usize;
        i += 2;
        if offset == 0 || offset > out.len() {
            return Err("Invalid LZ4 backreference".to_string());
        }

        let mut match_len = (token & 0x0f) + 4;
        if (token & 0x0f) == 15 {
            while i < src.len() {
                let b = src[i] as usize;
                i += 1;
                match_len += b;
                if b != 255 {
                    break;
                }
            }
        }
        for _ in 0..match_len {
            let b = out[out.len() - offset];
            out.push(b);
        }
    }
    Ok(out)
}

fn chromium_bookmarks(profile: &Path) -> Vec<Bookmark> {
    let mut found = Vec::new();
    for file in BOOKMARK_FILES {
        let Some(json) = read_json(&profile.join(file)) else { continue };
        for root in ["bookmark_bar", "other", "synced"] {
            collect_chromium_bookmarks(&json["roots"][root], &mut found);
        }
    }
    let mut seen = HashSet::new();
    found
        .into_iter()
        .filter(|(_, url)| seen.insert(url.clone()))
        .map(|(title, url)| Bookmark { title, url })
        .collect()
}

/// A folder that is removed again when it goes out of scope.
struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Reads the newest pages from a copy of the history database, because a running browser keeps
/// its own file locked. The copy lives in `scratch`, which is emptied before and after.
fn chromium_history(profile: &Path, scratch: &Path, limit: usize) -> Result<Vec<HistoryEntry>, String> {
    let _ = fs::remove_dir_all(scratch);
    fs::create_dir_all(scratch).map_err(|e| e.to_string())?;
    let scratch = TempDir(scratch.to_path_buf());
    let copy = scratch.0.join("History");
    fs::copy(profile.join("History"), &copy).map_err(|e| e.to_string())?;
    // Changes that the browser has not written to the main file yet.
    for extra in ["History-journal", "History-wal"] {
        let source = profile.join(extra);
        if source.is_file() {
            fs::copy(source, scratch.0.join(extra)).map_err(|e| e.to_string())?;
        }
    }
    let read = || -> rusqlite::Result<Vec<HistoryEntry>> {
        let db = rusqlite::Connection::open(&copy)?;
        let mut query = db.prepare(
            "SELECT url, title, last_visit_time FROM urls
             WHERE hidden = 0 AND last_visit_time > 0 AND length(url) <= 2048
               AND (url LIKE 'http://%' OR url LIKE 'https://%')
             ORDER BY last_visit_time DESC LIMIT ?1",
        )?;
        let rows = query.query_map([limit as i64], |row| {
            let visited = row.get::<_, i64>(2)? / 1_000_000 - CHROMIUM_EPOCH_OFFSET;
            Ok(HistoryEntry {
                url: row.get(0)?,
                title: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                timestamp: visited.max(0) as u64,
            })
        })?;
        rows.collect()
    };
    read().map_err(|e| e.to_string())
}

fn scratch_dir() -> PathBuf {
    storage::app_data_dir().join("import-tmp")
}

/// Deletes the copy of another browser's history if Zivar was stopped while it read it.
pub fn clean_up() {
    let _ = fs::remove_dir_all(scratch_dir());
}

/// Reads one profile of a Chromium browser. Can take a moment, so keep it off the main thread.
pub fn read_chromium(
    browser: &str,
    profile: &str,
    bookmarks: bool,
    history: bool,
) -> Result<Imported, String> {
    let label = chromium_label(browser);
    let root = chromium_user_data(browser).unwrap_or_default();
    if !chromium_profiles(&root).iter().any(|p| p.dir == profile) {
        return Err(format!("{label} has no data on this computer"));
    }
    let dir = root.join(profile);
    let mut found = Imported { browser: label, ..Imported::default() };
    if bookmarks {
        found.bookmarks = chromium_bookmarks(&dir);
    }
    if history {
        match chromium_history(&dir, &scratch_dir(), storage::MAX_HISTORY) {
            Ok(entries) => found.history = entries,
            Err(_) => found.history_failed = true,
        }
    }
    Ok(found)
}

pub fn read_firefox() -> Result<Imported, String> {
    let mut found_bookmarks: Vec<(String, String)> = Vec::new();
    let mut found_history: Vec<(String, String)> = Vec::new();
    let root = firefox_profiles_root()
        .ok_or_else(|| "Firefox profile directory not found".to_string())?;
    if !root.exists() {
        return Err("Firefox is not installed or has no profile data".to_string());
    }
    let mut latest_backup: Option<(std::time::SystemTime, PathBuf)> = None;
    let mut session_files: Vec<PathBuf> = Vec::new();

    if let Ok(profiles) = fs::read_dir(&root) {
        for prof in profiles.flatten() {
            let p = prof.path();
            if !p.is_dir() {
                continue;
            }
            let bdir = p.join("bookmarkbackups");
            if let Ok(bfiles) = fs::read_dir(&bdir) {
                for bf in bfiles.flatten() {
                    let bp = bf.path();
                    if bp.extension().and_then(|e| e.to_str()) == Some("jsonlz4") {
                        if let Ok(meta) = bf.metadata() {
                            if let Ok(mtime) = meta.modified() {
                                if latest_backup.as_ref().is_none_or(|(t, _)| mtime > *t) {
                                    latest_backup = Some((mtime, bp));
                                }
                            }
                        }
                    }
                }
            }
            let rec = p.join("sessionstore-backups").join("recovery.jsonlz4");
            if rec.exists() {
                session_files.push(rec);
            }
        }
    }

    if let Some((_, bp)) = latest_backup {
        if let Ok(raw) = fs::read(&bp) {
            if let Ok(json_bytes) = decompress_mozlz4(&raw) {
                if let Ok(val) = serde_json::from_slice::<Value>(&json_bytes) {
                    collect_firefox_bookmarks(&val, &mut found_bookmarks);
                }
            }
        }
    }
    for sf in session_files {
        if let Ok(raw) = fs::read(&sf) {
            if let Ok(json_bytes) = decompress_mozlz4(&raw) {
                if let Ok(val) = serde_json::from_slice::<Value>(&json_bytes) {
                    if let Some(windows) = val.get("windows").and_then(|w| w.as_array()) {
                        for win in windows {
                            if let Some(tabs) = win.get("tabs").and_then(|t| t.as_array()) {
                                for tab in tabs {
                                    if let Some(entries) =
                                        tab.get("entries").and_then(|e| e.as_array())
                                    {
                                        if let Some(last) = entries.last() {
                                            if let Some(url) =
                                                last.get("url").and_then(|u| u.as_str())
                                            {
                                                if url.starts_with("http://")
                                                    || url.starts_with("https://")
                                                {
                                                    let title = last
                                                        .get("title")
                                                        .and_then(|t| t.as_str())
                                                        .unwrap_or(url)
                                                        .to_string();
                                                    found_history.push((title, url.to_string()));
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    let now = storage::now_secs();
    Ok(Imported {
        browser: "Mozilla Firefox",
        bookmarks: found_bookmarks
            .into_iter()
            .map(|(title, url)| Bookmark { title, url })
            .collect(),
        history: found_history
            .into_iter()
            .map(|(title, url)| HistoryEntry { title, url, timestamp: now })
            .collect(),
        history_failed: false,
    })
}

/// Adds what is new. Pages visited in Zivar are never pushed out by imported ones.
pub fn merge(data: &mut PersistedData, found: Imported) -> ImportReport {
    let mut known: HashSet<String> = data.bookmarks.iter().map(|b| b.url.clone()).collect();
    let before = data.bookmarks.len();
    data.bookmarks
        .extend(found.bookmarks.into_iter().filter(|b| known.insert(b.url.clone())));
    let bookmarks_added = data.bookmarks.len() - before;

    let mut known: HashSet<String> = data.history.iter().map(|h| h.url.clone()).collect();
    let before = data.history.len();
    let room = history_room(data);
    data.history
        .extend(found.history.into_iter().filter(|h| known.insert(h.url.clone())).take(room));
    data.history.sort_by_key(|h| std::cmp::Reverse(h.timestamp));

    ImportReport {
        browser: found.browser,
        bookmarks_added,
        history_added: data.history.len() - before,
        history_failed: found.history_failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up Chrome data folder, removed when the test ends.
    fn chrome(name: &str) -> TempDir {
        let root = std::env::temp_dir().join(format!("zivar-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for profile in ["Default", "Profile 3", "Empty"] {
            fs::create_dir_all(root.join(profile)).unwrap();
        }
        fs::write(
            root.join("Local State"),
            r#"{"profile":{"last_used":"Profile 3","info_cache":{
                "Default":{"name":"Rumah"},"Profile 3":{"name":"Kantor"},
                "Empty":{"name":"Kosong"},"../Default":{"name":"Luar"}}}}"#,
        )
        .unwrap();
        fs::write(
            root.join("Default").join("Bookmarks"),
            r#"{"roots":{"bookmark_bar":{"type":"folder","children":[
                {"type":"url","name":"A","url":"https://a.id/"},
                {"type":"folder","name":"F","children":[{"type":"url","name":"B","url":"https://b.id/"}]},
                {"type":"url","name":"Skrip","url":"javascript:alert(1)"}]},
                "other":{"type":"folder","children":[{"type":"url","name":"A2","url":"https://a.id/"}]}}}"#,
        )
        .unwrap();
        fs::write(
            root.join("Profile 3").join("AccountBookmarks"),
            r#"{"roots":{"synced":{"type":"folder","children":[
                {"type":"url","name":"C","url":"https://c.id/"}]}}}"#,
        )
        .unwrap();
        TempDir(root)
    }

    fn write_history(profile: &Path, rows: &[(&str, &str, i64, i64)]) -> rusqlite::Connection {
        let db = rusqlite::Connection::open(profile.join("History")).unwrap();
        db.execute_batch(
            "CREATE TABLE urls (id INTEGER PRIMARY KEY, url LONGVARCHAR, title LONGVARCHAR,
             visit_count INTEGER, typed_count INTEGER, last_visit_time INTEGER, hidden INTEGER)",
        )
        .unwrap();
        for (url, title, unix, hidden) in rows {
            let time = (unix + CHROMIUM_EPOCH_OFFSET) * 1_000_000;
            db.execute(
                "INSERT INTO urls (url, title, last_visit_time, hidden) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![url, title, time, hidden],
            )
            .unwrap();
        }
        db
    }

    fn page(url: &str, timestamp: u64) -> HistoryEntry {
        HistoryEntry { title: String::new(), url: url.to_string(), timestamp }
    }

    #[test]
    fn profiles_are_listed_with_their_names() {
        let root = chrome("profiles");
        let found = chromium_profiles(&root.0);
        let summary: Vec<_> =
            found.iter().map(|p| (p.dir.as_str(), p.name.as_str(), p.bookmarks)).collect();
        assert_eq!(summary, [("Profile 3", "Kantor", 1), ("Default", "Rumah", 2)]);
        assert!(chromium_profiles(&root.0.join("nowhere")).is_empty());
    }

    #[test]
    fn history_comes_with_titles_and_times_while_the_browser_runs() {
        let root = chrome("history");
        let profile = root.0.join("Default");
        let db = write_history(
            &profile,
            &[
                ("https://lama.id/", "Lama", 1_700_000_000, 0),
                ("https://baru.id/", "Baru é", 1_700_000_500, 0),
                ("https://iklan.id/", "Bingkai", 1_700_000_600, 1),
                ("chrome://settings/", "Setelan", 1_700_000_700, 0),
            ],
        );
        db.execute_batch("PRAGMA locking_mode = EXCLUSIVE; BEGIN EXCLUSIVE; COMMIT;").unwrap();
        let scratch = root.0.join("scratch");
        let found = chromium_history(&profile, &scratch, 10).unwrap();
        let summary: Vec<_> =
            found.iter().map(|h| (h.url.as_str(), h.title.as_str(), h.timestamp)).collect();
        assert_eq!(
            summary,
            [
                ("https://baru.id/", "Baru é", 1_700_000_500),
                ("https://lama.id/", "Lama", 1_700_000_000),
            ]
        );
        assert_eq!(chromium_history(&profile, &scratch, 1).unwrap().len(), 1);
        assert!(!scratch.exists(), "the copy must not stay behind");
        drop(db);
    }

    #[test]
    fn history_not_yet_written_to_the_main_file_is_included() {
        let root = chrome("wal");
        let profile = root.0.join("Default");
        let db = write_history(&profile, &[]);
        db.pragma_update(None, "journal_mode", "WAL").unwrap();
        db.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
        db.execute(
            "INSERT INTO urls (url, title, last_visit_time, hidden) VALUES ('https://w.id/', 'W', ?1, 0)",
            [(CHROMIUM_EPOCH_OFFSET + 5) * 1_000_000],
        )
        .unwrap();
        let found = chromium_history(&profile, &root.0.join("scratch"), 10).unwrap();
        assert_eq!(found.len(), 1);
        drop(db);
    }

    #[test]
    fn a_broken_history_is_an_error() {
        let root = chrome("broken");
        let profile = root.0.join("Default");
        let scratch = root.0.join("scratch");
        assert!(chromium_history(&profile, &scratch, 10).is_err());
        fs::write(profile.join("History"), "not a database").unwrap();
        assert!(chromium_history(&profile, &scratch, 10).is_err());
        assert!(!scratch.exists());
    }

    #[test]
    fn importing_twice_adds_nothing_new() {
        let mut data = PersistedData::default();
        data.history.push(page("https://zivar.id/", 50));
        let found = || Imported {
            browser: "Google Chrome",
            bookmarks: vec![Bookmark { title: "A".into(), url: "https://a.id/".into() }],
            history: vec![page("https://b.id/", 90), page("https://c.id/", 10)],
            history_failed: false,
        };
        let report = merge(&mut data, found());
        assert_eq!((report.bookmarks_added, report.history_added), (1, 2));
        let order: Vec<_> = data.history.iter().map(|h| h.timestamp).collect();
        assert_eq!(order, [90, 50, 10]);
        let report = merge(&mut data, found());
        assert_eq!((report.bookmarks_added, report.history_added), (0, 0));
    }

    #[test]
    fn imported_history_never_replaces_your_own() {
        let mut data = PersistedData::default();
        for i in 0..storage::MAX_HISTORY as u64 - 1 {
            data.history.push(page(&format!("https://zivar.id/{i}"), 1));
        }
        assert_eq!(history_room(&data), 1);
        let history = vec![page("https://b.id/", 90), page("https://c.id/", 80)];
        let report = merge(&mut data, Imported { history, ..Imported::default() });
        assert_eq!(report.history_added, 1);
        assert_eq!(data.history.len(), storage::MAX_HISTORY);
        assert_eq!(history_room(&data), 0);
        assert_eq!(data.history[0].url, "https://b.id/");
    }
}
