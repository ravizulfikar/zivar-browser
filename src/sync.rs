//! Keeps bookmarks, history and passwords the same on several devices.
//!
//! Every device writes only its own file and reads those of the others, so no two devices ever
//! write the same one. What was changed or deleted follows from comparing with the last time, so
//! the rest of Zivar does not have to know about it. The newest change of an item wins.
//!
//! The files are encrypted before they leave this computer. Passwords have a key of their own,
//! which is only there while the vault is open.

use crate::crypt;
use crate::storage::{Bookmark, HistoryEntry, MAX_HISTORY};
use crate::vault::VaultEntry;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::{BTreeMap, HashSet};

/// How long a deleted item is remembered, in milliseconds. A device that was off for longer
/// brings the item back.
const REMEMBER_DELETED: u64 = 180 * 24 * 60 * 60 * 1000;

/// Between the website and the username in the key of a login. Neither can have it.
const BETWEEN: char = '\u{0}';

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item<T> {
    /// When it changed, in milliseconds since 1970.
    at: u64,
    /// The device that changed it, which decides when two changes have the same time.
    by: String,
    /// `None` once it is deleted.
    value: Option<T>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Shelf<T>(BTreeMap<String, Item<T>>);

impl<T> Default for Shelf<T> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<T: Clone + PartialEq> Shelf<T> {
    /// Takes over what changed on this device since the last time.
    fn note(&mut self, current: BTreeMap<String, T>, device: &str, now: u64) {
        for (key, item) in &mut self.0 {
            if item.value.is_some() && !current.contains_key(key) {
                // A clock that runs behind must not make the change look older than what it changes.
                *item = Item { at: now.max(item.at + 1), by: device.to_string(), value: None };
            }
        }
        for (key, value) in current {
            let old = self.0.get(&key);
            if old.is_some_and(|item| item.value.as_ref() == Some(&value)) {
                continue;
            }
            let at = old.map_or(now, |item| now.max(item.at + 1));
            self.0.insert(key, Item { at, by: device.to_string(), value: Some(value) });
        }
    }

    fn merge(&mut self, other: &Self) {
        for (key, theirs) in &other.0 {
            let newer = self.0.get(key).is_none_or(|ours| (theirs.at, &theirs.by) > (ours.at, &ours.by));
            if newer {
                self.0.insert(key.clone(), theirs.clone());
            }
        }
    }

    fn forget_old(&mut self, now: u64) {
        self.0.retain(|_, item| item.value.is_some() || item.at + REMEMBER_DELETED > now);
    }

    fn live(&self) -> impl Iterator<Item = (&String, &T, u64)> {
        self.0.iter().filter_map(|(key, item)| Some((key, item.value.as_ref()?, item.at)))
    }
}

/// What is there to read without the key of the passwords.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Pages {
    /// The title, by address.
    bookmarks: Shelf<String>,
    /// The title, by time and address.
    visits: Shelf<String>,
    /// All visits up to this time are deleted, in seconds since 1970.
    cleared: u64,
}

fn visit_key(visit: &HistoryEntry) -> String {
    format!("{:010} {}", visit.timestamp, visit.url)
}

fn visit_time(key: &str) -> u64 {
    key.split(' ').next().and_then(|time| time.parse().ok()).unwrap_or(0)
}

impl Pages {
    pub fn note(&mut self, bookmarks: &[Bookmark], history: &[HistoryEntry], device: &str, now: u64) {
        let current = bookmarks.iter().map(|b| (b.url.clone(), b.title.clone())).collect();
        self.bookmarks.note(current, device, now);

        if history.is_empty() {
            let last = self.visits.live().map(|(key, ..)| visit_time(key)).max();
            self.cleared = self.cleared.max(last.unwrap_or(0));
        } else if history.len() >= MAX_HISTORY {
            // The oldest visits made room for new ones. Nobody deleted them.
            let oldest = history.iter().map(|visit| visit.timestamp).min().unwrap_or(0);
            self.visits.0.retain(|key, _| visit_time(key) >= oldest);
        }
        let current = history.iter().map(|visit| (visit_key(visit), visit.title.clone())).collect();
        self.visits.note(current, device, now);
        self.tidy(now);
    }

    pub fn merge(&mut self, other: &Self, now: u64) {
        self.bookmarks.merge(&other.bookmarks);
        self.visits.merge(&other.visits);
        self.cleared = self.cleared.max(other.cleared);
        self.tidy(now);
    }

    fn tidy(&mut self, now: u64) {
        let cleared = self.cleared;
        self.visits.0.retain(|key, _| visit_time(key) > cleared);
        self.bookmarks.forget_old(now);
        self.visits.forget_old(now);
        let times: Vec<u64> = self.visits.live().map(|(key, ..)| visit_time(key)).collect();
        if times.len() > MAX_HISTORY {
            // The keys are in the order of time.
            let oldest = times[times.len() - MAX_HISTORY];
            self.visits.0.retain(|key, _| visit_time(key) >= oldest);
        }
    }

    /// Brings the lists of this device up to date. `true` when something changed.
    pub fn put(&self, bookmarks: &mut Vec<Bookmark>, history: &mut Vec<HistoryEntry>) -> bool {
        let before = bookmarks.len();
        let mut changed = false;
        bookmarks.retain_mut(|mark| {
            let Some(title) = self.bookmarks.0.get(&mark.url).and_then(|item| item.value.as_ref()) else {
                return false;
            };
            if mark.title != *title {
                mark.title.clone_from(title);
                changed = true;
            }
            true
        });
        changed |= bookmarks.len() != before;
        let known: HashSet<String> = bookmarks.iter().map(|mark| mark.url.clone()).collect();
        let mut new: Vec<_> = self.bookmarks.live().filter(|(url, ..)| !known.contains(*url)).collect();
        new.sort_by_key(|(.., at)| *at);
        for (url, title, _) in new {
            // Zivar puts new bookmarks first.
            bookmarks.insert(0, Bookmark { title: title.clone(), url: url.clone() });
            changed = true;
        }

        let mut visits: Vec<HistoryEntry> = self
            .visits
            .live()
            .filter_map(|(key, title, _)| {
                let (_, url) = key.split_once(' ')?;
                Some(HistoryEntry { title: title.clone(), url: url.to_string(), timestamp: visit_time(key) })
            })
            .collect();
        visits.reverse();
        visits.truncate(MAX_HISTORY);
        let keys = |list: &[HistoryEntry]| -> BTreeMap<String, String> {
            list.iter().map(|visit| (visit_key(visit), visit.title.clone())).collect()
        };
        if keys(&visits) != keys(history) {
            *history = visits;
            changed = true;
        }
        changed
    }
}

/// The passwords of a website and a username. More than one is rare, but an import can bring them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Logins(Shelf<Vec<String>>);

fn login_lists(entries: &[VaultEntry]) -> BTreeMap<String, Vec<String>> {
    let mut lists: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for entry in entries {
        let key = format!("{}{BETWEEN}{}", entry.domain, entry.username);
        lists.entry(key).or_default().push(entry.password.clone());
    }
    for list in lists.values_mut() {
        list.sort();
        list.dedup();
    }
    lists
}

impl Logins {
    pub fn note(&mut self, entries: &[VaultEntry], device: &str, now: u64) {
        self.0.note(login_lists(entries), device, now);
        self.0.forget_old(now);
    }

    pub fn merge(&mut self, other: &Self, now: u64) {
        self.0.merge(&other.0);
        self.0.forget_old(now);
    }

    /// Brings the vault up to date. `true` when something changed.
    pub fn put(&self, entries: &mut Vec<VaultEntry>) -> bool {
        let ours = login_lists(entries);
        let theirs: BTreeMap<_, _> = self.0.live().map(|(key, list, _)| (key.clone(), list.clone())).collect();
        if ours == theirs {
            return false;
        }
        entries.retain(|entry| {
            let key = format!("{}{BETWEEN}{}", entry.domain, entry.username);
            theirs.get(&key).is_some_and(|list| list.contains(&entry.password))
        });
        let mut next_id = entries.iter().map(|entry| entry.id).max().unwrap_or(0) + 1;
        for (key, list) in &theirs {
            let Some((domain, username)) = key.split_once(BETWEEN) else { continue };
            for password in list {
                let known = ours.get(key).is_some_and(|ours| ours.contains(password));
                if !known {
                    entries.push(VaultEntry {
                        id: next_id,
                        domain: domain.to_string(),
                        username: username.to_string(),
                        password: password.clone(),
                    });
                    next_id += 1;
                }
            }
        }
        true
    }
}

/// The keys of all devices together. They come from the master password.
#[derive(Clone)]
pub struct Keys {
    pub pages: [u8; 32],
    pub logins: [u8; 32],
}

/// What a new device needs to make the same keys. Anyone may read it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lock {
    version: u32,
    salt: String,
    /// Opens only with the right password.
    check: String,
}

const VERSION: u32 = 1;
const CHECK: &[u8] = b"zivar";

impl Keys {
    fn new(master: &str, salt: &[u8]) -> Self {
        let slow = crypt::slow_key(master, salt);
        Self {
            pages: crypt::key_for(&slow, "zivar-sync bookmarks and history"),
            logins: crypt::key_for(&slow, "zivar-sync passwords"),
        }
    }
}

/// Starts with new keys, for the first device.
pub fn new_lock(master: &str) -> Result<(Lock, Keys), String> {
    let salt = crypt::random::<16>()?;
    let keys = Keys::new(master, &salt);
    let check = STANDARD.encode(crypt::seal(&keys.pages, CHECK)?);
    Ok((Lock { version: VERSION, salt: STANDARD.encode(salt), check }, keys))
}

/// The keys the first device made, for every other one.
pub fn open_lock(lock: &Lock, master: &str) -> Result<Keys, String> {
    if lock.version > VERSION {
        return Err("Another device uses a newer Zivar. Update Zivar here first.".into());
    }
    let damaged = |_| "The synced data is damaged".to_string();
    let keys = Keys::new(master, &STANDARD.decode(&lock.salt).map_err(damaged)?);
    let check = STANDARD.decode(&lock.check).map_err(damaged)?;
    match crypt::open(&keys.pages, &check) {
        Some(text) if text == CHECK => Ok(keys),
        _ => Err("Wrong master password".into()),
    }
}

/// What a device leaves for the others.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Parcel {
    version: u32,
    pages: String,
    /// Empty until the vault was open once. While it is locked, the last one stays.
    logins: String,
}

fn seal<T: Serialize>(key: &[u8; 32], value: &T) -> Result<String, String> {
    let json = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    Ok(STANDARD.encode(crypt::seal(key, &json)?))
}

fn open<T: DeserializeOwned>(key: &[u8; 32], text: &str) -> Option<T> {
    serde_json::from_slice(&crypt::open(key, &STANDARD.decode(text).ok()?)?).ok()
}

impl Parcel {
    pub fn new(pages: &Pages, key: &[u8; 32], logins: String) -> Result<Self, String> {
        Ok(Self { version: VERSION, pages: seal(key, pages)?, logins })
    }

    /// `None` when it is damaged, half written or from a newer Zivar. The next one may be fine.
    pub fn pages(&self, key: &[u8; 32]) -> Option<Pages> {
        (self.version == VERSION).then(|| open(key, &self.pages))?
    }

    pub fn logins(&self, key: &[u8; 32]) -> Option<Logins> {
        (self.version == VERSION).then(|| open(key, &self.logins))?
    }
}

pub fn seal_logins(logins: &Logins, key: &[u8; 32]) -> Result<String, String> {
    seal(key, logins)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A device with its lists and what it remembers of them.
    #[derive(Default)]
    struct Device {
        name: &'static str,
        marks: Vec<Bookmark>,
        history: Vec<HistoryEntry>,
        vault: Vec<VaultEntry>,
        pages: Pages,
        logins: Logins,
    }

    impl Device {
        fn new(name: &'static str) -> Self {
            Self { name, ..Default::default() }
        }

        fn mark(&mut self, url: &str, title: &str) {
            self.marks.retain(|m| m.url != url);
            self.marks.insert(0, Bookmark { title: title.into(), url: url.into() });
        }

        fn visit(&mut self, url: &str, timestamp: u64) {
            self.history.insert(0, HistoryEntry { title: String::new(), url: url.into(), timestamp });
            self.history.truncate(MAX_HISTORY);
        }

        fn login(&mut self, username: &str, password: &str) {
            self.vault.retain(|e| e.username != username);
            let id = self.vault.len() as u32 + 1;
            self.vault.push(VaultEntry { id, domain: "a.id".into(), username: username.into(), password: password.into() });
        }

        fn note(&mut self, now: u64) {
            self.pages.note(&self.marks, &self.history, self.name, now);
            self.logins.note(&self.vault, self.name, now);
        }

        fn read(&mut self, other: &Device, now: u64) {
            self.pages.merge(&other.pages, now);
            self.logins.merge(&other.logins, now);
            self.pages.put(&mut self.marks, &mut self.history);
            self.logins.put(&mut self.vault);
        }

        fn state(&self) -> (Vec<String>, Vec<String>, Vec<String>) {
            let mut marks: Vec<_> = self.marks.iter().map(|m| format!("{} {}", m.url, m.title)).collect();
            let mut vault: Vec<_> = self.vault.iter().map(|e| format!("{} {}", e.username, e.password)).collect();
            marks.sort();
            vault.sort();
            (marks, self.history.iter().map(visit_key).collect(), vault)
        }
    }

    fn sync(a: &mut Device, b: &mut Device, now: u64) {
        a.note(now);
        b.note(now);
        a.read(b, now);
        b.read(a, now);
        assert_eq!(a.state(), b.state());
        // Doing it again changes nothing.
        let (pages, logins) = (a.pages.clone(), a.logins.clone());
        a.note(now + 1);
        a.read(b, now + 1);
        assert_eq!((&a.pages, &a.logins), (&pages, &logins));
    }

    #[test]
    fn both_devices_end_up_with_everything() {
        let (mut a, mut b) = (Device::new("a"), Device::new("b"));
        a.mark("https://satu.id/", "Satu");
        a.visit("https://satu.id/", 100);
        a.login("budi", "p1");
        b.mark("https://dua.id/", "Dua");
        b.visit("https://dua.id/", 200);
        b.login("sari", "p2");
        sync(&mut a, &mut b, 1000);
        assert_eq!((a.marks.len(), a.history.len(), a.vault.len()), (2, 2, 2));
        assert_eq!(a.history[0].url, "https://dua.id/");
    }

    #[test]
    fn deleted_items_stay_deleted_and_the_newest_change_wins() {
        let (mut a, mut b) = (Device::new("a"), Device::new("b"));
        a.mark("https://satu.id/", "Satu");
        a.mark("https://dua.id/", "Dua");
        a.login("budi", "lama");
        a.login("sari", "p");
        sync(&mut a, &mut b, 1000);
        a.marks.retain(|m| m.url != "https://satu.id/");
        a.vault.retain(|e| e.username != "sari");
        a.login("budi", "baru");
        sync(&mut a, &mut b, 2000);
        assert_eq!(b.state().0, ["https://dua.id/ Dua"]);
        assert_eq!(b.state().2, ["budi baru"]);
        b.mark("https://dua.id/", "Nama lain");
        a.note(2500);
        sync(&mut a, &mut b, 3000);
        assert_eq!(a.marks[0].title, "Nama lain");
        // Added again after it was deleted.
        b.mark("https://satu.id/", "Satu lagi");
        sync(&mut a, &mut b, 4000);
        assert_eq!(a.marks.len(), 2);
    }

    #[test]
    fn a_slow_clock_does_not_undo_a_change() {
        let (mut a, mut b) = (Device::new("a"), Device::new("b"));
        a.login("budi", "lama");
        sync(&mut a, &mut b, 9000);
        b.login("budi", "baru");
        b.note(100);
        a.read(&b, 9000);
        assert_eq!(a.vault[0].password, "baru");
    }

    #[test]
    fn clearing_the_history_clears_it_everywhere() {
        let (mut a, mut b) = (Device::new("a"), Device::new("b"));
        a.visit("https://satu.id/", 100);
        b.visit("https://dua.id/", 200);
        sync(&mut a, &mut b, 1000);
        a.history.clear();
        sync(&mut a, &mut b, 2000);
        assert!(b.history.is_empty() && b.pages.visits.0.is_empty());
        b.visit("https://tiga.id/", 300);
        sync(&mut a, &mut b, 3000);
        assert_eq!(a.history.len(), 1);
    }

    #[test]
    fn a_full_history_makes_room_without_deleting_on_other_devices() {
        let (mut a, mut b) = (Device::new("a"), Device::new("b"));
        for time in 1..=MAX_HISTORY as u64 {
            a.visit(&format!("https://a.id/{time}"), time * 10);
        }
        sync(&mut a, &mut b, 1000);
        a.visit("https://baru.id/", 90_000);
        sync(&mut a, &mut b, 2000);
        assert_eq!((b.history.len(), b.history[0].url.as_str()), (MAX_HISTORY, "https://baru.id/"));
        assert!(b.pages.visits.0.values().all(|item| item.value.is_some()));
        // One visit deleted by hand is gone on both, also with a full list.
        a.history.retain(|visit| visit.timestamp != 90_000);
        sync(&mut a, &mut b, 3000);
        assert!(b.history.iter().all(|visit| visit.url != "https://baru.id/"));
    }

    #[test]
    fn two_passwords_for_one_username_survive() {
        let (mut a, mut b) = (Device::new("a"), Device::new("b"));
        a.login("budi", "satu");
        a.vault.push(VaultEntry { id: 9, password: "dua".into(), ..a.vault[0].clone() });
        sync(&mut a, &mut b, 1000);
        assert_eq!(b.vault.len(), 2);
        assert_ne!(b.vault[0].id, b.vault[1].id);
        // Entries that did not change keep their ids.
        assert_eq!((a.vault[0].id, a.vault[1].id), (1, 9));
    }

    #[test]
    fn only_the_master_password_opens_a_parcel() {
        let (lock, keys) = new_lock("utama").unwrap();
        assert!(open_lock(&lock, "salah").is_err());
        let same = open_lock(&lock, "utama").unwrap();
        let mut a = Device::new("a");
        a.mark("https://rahasia.id/", "Rahasia");
        a.login("budi", "sandi-budi");
        a.note(1000);
        let logins = seal_logins(&a.logins, &keys.logins).unwrap();
        let parcel = Parcel::new(&a.pages, &keys.pages, logins).unwrap();
        let text = serde_json::to_string(&parcel).unwrap();
        assert!(!text.contains("rahasia") && !text.contains("budi"));
        assert_eq!(parcel.pages(&same.pages).unwrap(), a.pages);
        assert_eq!(parcel.logins(&same.logins).unwrap(), a.logins);
        // The key that is there while the vault is locked does not open the passwords.
        assert!(parcel.logins(&same.pages).is_none());
    }
}
