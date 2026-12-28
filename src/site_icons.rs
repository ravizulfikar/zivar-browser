//! The little pictures of websites, taken from the pages that the person opens. Asking a service for
//! them would tell it about every page the person visits or has saved.

use base64::{Engine as _, prelude::BASE64_STANDARD};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use url::Url;

use crate::{sealed, storage};

const MOST: usize = 400;
/// Pictures are small. A larger one is not worth its place.
pub const LARGEST: usize = 32 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Icon {
    /// A PNG file, in base64.
    png: String,
    seen: u64,
}

/// By the host of the website.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SiteIcons(BTreeMap<String, Icon>);

fn file_path() -> PathBuf {
    storage::app_data_dir().join("site-icons.json")
}

impl SiteIcons {
    pub fn load() -> Self {
        sealed::read(&file_path()).and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
    }

    pub fn save(&self) {
        if let Ok(text) = serde_json::to_vec(self) {
            let _ = sealed::write(&file_path(), &text);
        }
    }

    /// Takes the picture of the page at this address. `true` when it is another one than before.
    pub fn add(&mut self, address: &str, png: &[u8], now: u64) -> bool {
        let url = Url::parse(address).ok().filter(|url| matches!(url.scheme(), "http" | "https"));
        let Some(host) = url.as_ref().and_then(|url| url.host_str()) else { return false };
        if png.is_empty() || png.len() > LARGEST || host.starts_with("rustbrowser.") {
            return false;
        }
        let png = BASE64_STANDARD.encode(png);
        if let Some(known) = self.0.get_mut(host).filter(|known| known.png == png) {
            known.seen = now;
            return false;
        }
        self.0.insert(host.to_string(), Icon { png, seen: now });
        if self.0.len() > MOST {
            let oldest = self.0.iter().min_by_key(|(_, icon)| icon.seen).map(|(host, _)| host.clone());
            oldest.and_then(|host| self.0.remove(&host));
        }
        true
    }

    pub fn clear(&mut self) {
        self.0.clear();
        sealed::remove(&file_path());
    }

    /// Hands all pictures to the toolbar.
    pub fn script(&self) -> String {
        let icons: BTreeMap<_, _> = self.0.iter().map(|(host, icon)| (host, &icon.png)).collect();
        format!("window.onSiteIcons({});", serde_json::to_string(&icons).unwrap_or_else(|_| "{}".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icons_seen_longest_ago_make_room() {
        let mut icons = SiteIcons::default();
        assert!(icons.add("https://a.id/satu", b"png", 1));
        assert!(!icons.add("https://a.id/dua", b"png", 9000));
        assert!(icons.add("https://a.id/", b"baru", 9001));
        for other in ["zivar://settings", "http://rustbrowser.newtab/", "about:blank", "file:///C:/a.html"] {
            assert!(!icons.add(other, b"png", 1), "{other}");
        }
        assert!(!icons.add("https://besar.id/", &vec![0; LARGEST + 1], 1));
        for number in 0..MOST as u64 {
            assert!(icons.add(&format!("https://s{number}.id/"), b"png", 100 + number));
        }
        assert_eq!(icons.0.len(), MOST);
        assert!(icons.0.contains_key("a.id") && !icons.0.contains_key("s0.id"));
    }
}
