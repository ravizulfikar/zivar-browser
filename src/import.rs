use crate::storage::{self, Bookmark, PersistedData};
use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

pub struct ImportReport {
    pub browser: String,
    pub bookmarks_added: usize,
    pub history_added: usize,
}

fn chromium_profile_dirs(browser: &str) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(target_os = "windows")]
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let base = PathBuf::from(local);
        let rel = match browser {
            "edge" => base.join("Microsoft").join("Edge").join("User Data"),
            "brave" => base.join("BraveSoftware").join("Brave-Browser").join("User Data"),
            _ => base.join("Google").join("Chrome").join("User Data"),
        };
        dirs.push(rel.join("Default"));
        dirs.push(rel.join("Profile 1"));
    }
    #[cfg(target_os = "macos")]
    if let Ok(home) = std::env::var("HOME") {
        let base = PathBuf::from(home).join("Library").join("Application Support");
        let rel = match browser {
            "edge" => base.join("Microsoft Edge"),
            "brave" => base.join("BraveSoftware").join("Brave-Browser"),
            _ => base.join("Google").join("Chrome"),
        };
        dirs.push(rel.join("Default"));
        dirs.push(rel.join("Profile 1"));
    }
    #[cfg(target_os = "linux")]
    if let Ok(home) = std::env::var("HOME") {
        let base = PathBuf::from(home).join(".config");
        let rel = match browser {
            "edge" => base.join("microsoft-edge"),
            "brave" => base.join("BraveSoftware").join("Brave-Browser"),
            _ => base.join("google-chrome"),
        };
        dirs.push(rel.join("Default"));
        dirs.push(rel.join("Profile 1"));
        if browser == "chrome" {
            dirs.push(base.join("chromium").join("Default"));
        }
    }
    dirs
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

/// Extract clean HTTP(S) URLs from a temporary copy of a Chromium History SQLite file (lock-safe, zero C deps).
fn scan_sqlite_history_urls(db_path: &Path, limit: usize) -> Vec<(String, String)> {
    let tmp = std::env::temp_dir().join(format!("zivar_hist_import_{}.tmp", storage::now_secs()));
    if fs::copy(db_path, &tmp).is_err() {
        return Vec::new();
    }
    let bytes = fs::read(&tmp).unwrap_or_default();
    let _ = fs::remove_file(&tmp);

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut i = 0usize;
    while i + 10 < bytes.len() && out.len() < limit {
        if bytes[i..].starts_with(b"https://") || bytes[i..].starts_with(b"http://") {
            let start = i;
            let mut end = i;
            while end < bytes.len()
                && end - start < 240
                && bytes[end].is_ascii_graphic()
                && !matches!(bytes[end], b'"' | b'\'' | b'<' | b'>' | b'\\' | b'`')
            {
                end += 1;
            }
            if let Ok(url) = std::str::from_utf8(&bytes[start..end]) {
                if url.len() >= 12 && url.contains('.') && !url.contains("localhost:") {
                    let clean = url.trim_end_matches(|c| matches!(c, '.' | ',' | ';' | ')'));
                    if seen.insert(clean.to_string()) {
                        let host = url::Url::parse(clean)
                            .ok()
                            .and_then(|u| u.host_str().map(|h| h.to_string()))
                            .unwrap_or_else(|| clean.to_string());
                        out.push((host, clean.to_string()));
                    }
                }
            }
            i = end;
        } else {
            i += 1;
        }
    }
    out
}

pub fn import_from_browser(browser: &str, data: &mut PersistedData) -> Result<ImportReport, String> {
    let mut found_bookmarks: Vec<(String, String)> = Vec::new();
    let mut found_history: Vec<(String, String)> = Vec::new();

    let label = match browser {
        "firefox" => {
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
            "Firefox"
        }
        other => {
            let dirs = chromium_profile_dirs(other);
            let mut matched_any = false;
            for dir in dirs {
                let bm_path = dir.join("Bookmarks");
                if bm_path.exists() {
                    matched_any = true;
                    if let Ok(txt) = fs::read_to_string(&bm_path) {
                        if let Ok(val) = serde_json::from_str::<Value>(&txt) {
                            if let Some(roots) = val.get("roots").and_then(|r| r.as_object()) {
                                for root in roots.values() {
                                    collect_chromium_bookmarks(root, &mut found_bookmarks);
                                }
                            }
                        }
                    }
                }
                let hist_path = dir.join("History");
                if hist_path.exists() {
                    matched_any = true;
                    let mut scanned = scan_sqlite_history_urls(&hist_path, 80);
                    found_history.append(&mut scanned);
                }
            }
            if !matched_any {
                return Err(format!("No {other} profile found on this computer"));
            }
            match other {
                "edge" => "Microsoft Edge",
                "brave" => "Brave",
                _ => "Google Chrome",
            }
        }
    };

    let mut existing_bm: HashSet<String> = data.bookmarks.iter().map(|b| b.url.clone()).collect();
    let mut bookmarks_added = 0usize;
    for (title, url) in found_bookmarks {
        if existing_bm.insert(url.clone()) {
            data.bookmarks.push(Bookmark { title, url });
            bookmarks_added += 1;
        }
    }

    let mut existing_hist: HashSet<String> = data.history.iter().map(|h| h.url.clone()).collect();
    let mut history_added = 0usize;
    for (title, url) in found_history.into_iter().take(100) {
        if existing_hist.insert(url.clone()) {
            storage::record_history(data, title, url);
            history_added += 1;
        }
    }

    storage::save_data(data);
    Ok(ImportReport {
        browser: label.to_string(),
        bookmarks_added,
        history_added,
    })
}
