use crate::{connection, crypt, storage};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultEntry {
    pub id: u32,
    pub domain: String,
    pub username: String,
    pub password: String,
}

fn vault_file_path() -> PathBuf {
    storage::app_data_dir().join("vault.enc")
}

pub fn vault_exists() -> bool {
    vault_file_path().exists()
}

/// How the file starts since the key takes long to guess. Files from before have no such start.
const MARK: &str = "zivar-vault-2:";

/// The key of the first version. It is quick to guess, so it only opens old files.
fn old_key(master: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(master.as_bytes());
    hasher.update(b":zivar-vault-v1");
    hasher.finalize().into()
}

/// The last key and what it was made from, because making one takes a moment on purpose.
static LAST_KEY: Mutex<Option<(String, [u8; 16], [u8; 32])>> = Mutex::new(None);

/// The key for a password and the salt of its file. Every guess of the password costs as much work.
fn derive_key(master: &str, salt: [u8; 16]) -> [u8; 32] {
    let mut last = LAST_KEY.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((of, with, key)) = &*last {
        if of == master && *with == salt {
            return *key;
        }
    }
    let key = crypt::slow_key(master, &salt);
    *last = Some((master.to_string(), salt, key));
    key
}

/// The salt in use for this password, or a new one.
fn salt_for(master: &str) -> Result<[u8; 16], String> {
    let last = LAST_KEY.lock().unwrap_or_else(|e| e.into_inner());
    match &*last {
        Some((of, salt, _)) if of == master => Ok(*salt),
        _ => crypt::random(),
    }
}

/// Forgets the key, for when the vault is locked.
pub fn forget_key() {
    *LAST_KEY.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The logins in the text of a vault file, and whether that file is of the first version.
fn open_file(text: &str, master: &str) -> Result<(Vec<VaultEntry>, bool), String> {
    let corrupted = || "Corrupted vault file".to_string();
    let text = text.trim();
    let (raw, old) = match text.strip_prefix(MARK) {
        Some(rest) => (rest, false),
        None => (text, true),
    };
    let raw = STANDARD.decode(raw).map_err(|_| corrupted())?;
    let (key, sealed) = if old {
        (old_key(master), &raw[..])
    } else {
        let (salt, sealed) = raw.split_first_chunk::<16>().ok_or_else(corrupted)?;
        (derive_key(master, *salt), sealed)
    };
    if sealed.len() < 13 {
        return Err(corrupted());
    }
    let plaintext = crypt::open(&key, sealed).ok_or("Wrong master password")?;
    let entries = serde_json::from_slice(&plaintext).map_err(|_| "Invalid vault data".to_string())?;
    Ok((entries, old))
}

fn seal_file(entries: &[VaultEntry], master: &str) -> Result<String, String> {
    let json = serde_json::to_vec(entries).map_err(|e| e.to_string())?;
    let salt = salt_for(master)?;
    let mut raw = salt.to_vec();
    raw.extend(crypt::seal(&derive_key(master, salt), &json)?);
    Ok(format!("{MARK}{}", STANDARD.encode(raw)))
}

pub fn unlock_or_create(master: &str) -> Result<Vec<VaultEntry>, String> {
    if master.is_empty() {
        return Err("Master password cannot be empty".to_string());
    }
    let path = vault_file_path();
    if !path.exists() {
        save_vault(master, &[])?;
        return Ok(Vec::new());
    }

    let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let (entries, old) = open_file(&text, master)?;
    if old {
        // The old file stays as it is when this fails, and the next time tries again.
        let _ = save_vault(master, &entries);
    }
    Ok(entries)
}

pub fn save_vault(master: &str, entries: &[VaultEntry]) -> Result<(), String> {
    let text = seal_file(entries, master)?;

    // Writing beside the file first keeps the old passwords if the computer stops halfway.
    let path = vault_file_path();
    let unfinished = path.with_extension("enc.tmp");
    fs::write(&unfinished, text).map_err(|e| e.to_string())?;
    fs::rename(&unfinished, &path).map_err(|e| e.to_string())
}

/// Whether the vault can open by itself. That needs a system that keeps the key for this account.
pub const CAN_STAY_OPEN: bool = cfg!(target_os = "windows");

fn key_file_path() -> PathBuf {
    storage::app_data_dir().join("vault.key")
}

/// Lets the vault open by itself from now on, only for this account on this computer.
pub fn stay_open(master: &str) -> Result<(), String> {
    let key = connection::protect(master);
    if key.is_empty() {
        return Err("The system cannot keep the key".to_string());
    }
    fs::write(key_file_path(), key).map_err(|e| e.to_string())
}

pub fn stays_open() -> bool {
    CAN_STAY_OPEN && key_file_path().exists()
}

pub fn ask_again() {
    let _ = fs::remove_file(key_file_path());
}

/// Opens the vault without a question if the person wanted that.
pub fn open_by_itself() -> Option<(String, Vec<VaultEntry>)> {
    if !stays_open() || !vault_exists() {
        return None;
    }
    let master = connection::unprotect(&fs::read_to_string(key_file_path()).ok()?);
    let entries = unlock_or_create(&master).ok()?;
    Some((master, entries))
}

/// Adds the logins from a password file exported by Chrome and other browsers, and returns how
/// many were new. Logins that are already there stay as they are.
pub fn add_from_csv(entries: &mut Vec<VaultEntry>, text: &str) -> Result<usize, String> {
    let mut reader = csv::ReaderBuilder::new()
        .flexible(true)
        .from_reader(text.trim_start_matches('\u{feff}').as_bytes());
    let headers = reader.headers().map_err(|_| "The file cannot be read".to_string())?.clone();
    let column = |name: &str| headers.iter().position(|h| h.trim().eq_ignore_ascii_case(name));
    let (Some(url), Some(username), Some(password)) =
        (column("url"), column("username"), column("password"))
    else {
        return Err("This is not a password file exported by a browser".to_string());
    };

    let mut known: HashSet<(String, String, String)> = entries
        .iter()
        .map(|e| (e.domain.clone(), e.username.clone(), e.password.clone()))
        .collect();
    let mut next_id = entries.iter().map(|e| e.id).max().unwrap_or(0) + 1;
    let before = entries.len();
    for row in reader.records() {
        let row = row.map_err(|_| "The file is damaged".to_string())?;
        // Logins of Android apps have no website to use them on.
        let site = url::Url::parse(row.get(url).unwrap_or_default())
            .ok()
            .filter(|u| matches!(u.scheme(), "http" | "https"));
        let Some(domain) = site.as_ref().and_then(|u| u.host_str()) else { continue };
        let username = row.get(username).unwrap_or_default();
        let password = row.get(password).unwrap_or_default();
        if password.is_empty() {
            continue;
        }
        let login = (domain.to_string(), username.to_string(), password.to_string());
        if known.insert(login.clone()) {
            let (domain, username, password) = login;
            entries.push(VaultEntry { id: next_id, domain, username, password });
            next_id += 1;
        }
    }
    Ok(entries.len() - before)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn login() -> Vec<VaultEntry> {
        vec![VaultEntry { id: 1, domain: "a.id".into(), username: "budi".into(), password: "rahasia".into() }]
    }

    #[test]
    fn files_of_the_first_version_still_open() {
        // Sealed the way version 1.0.0 did it: a nonce, then the logins under the quick key.
        let json = serde_json::to_vec(&login()).unwrap();
        let old = STANDARD.encode(crypt::seal(&old_key("utama"), &json).unwrap());
        let (entries, is_old) = open_file(&old, "utama").unwrap();
        assert!(is_old && entries[0].password == "rahasia");
        assert_eq!(open_file(&old, "salah").unwrap_err(), "Wrong master password");
        let new = seal_file(&entries, "utama").unwrap();
        assert!(new.starts_with(MARK) && !open_file(&new, "utama").unwrap().1);
    }

    #[test]
    fn only_the_right_password_opens_the_vault() {
        let file = seal_file(&login(), "utama").unwrap();
        assert_eq!(open_file(&file, "utama").unwrap().0[0].username, "budi");
        assert_eq!(open_file(&file, "Utama").unwrap_err(), "Wrong master password");
        assert_eq!(open_file("zivar-vault-2:AAAA", "utama").unwrap_err(), "Corrupted vault file");
        assert_ne!(seal_file(&login(), "utama").unwrap(), file);
    }

    #[test]
    fn chrome_password_file_is_added_once() {
        let csv = "\u{feff}name,url,username,password,note\r\n\
            contoh.id,https://contoh.id/login,budi,\"a,\"\"b\"\"\",\r\n\
            contoh.id,https://contoh.id/lain,budi,\"a,\"\"b\"\"\",\r\n\
            contoh.id,https://contoh.id/,sari,rahasia,\"dua\nbaris\"\r\n\
            Aplikasi,android://hash@com.contoh/,budi,x,\r\n\
            kosong.id,https://kosong.id/,budi,,\r\n";
        let mut entries = vec![VaultEntry {
            id: 7,
            domain: "lama.id".into(),
            username: "budi".into(),
            password: "p".into(),
        }];
        assert_eq!(add_from_csv(&mut entries, csv), Ok(2));
        assert_eq!((entries[1].id, entries[1].password.as_str()), (8, "a,\"b\""));
        assert_eq!((entries[2].id, entries[2].username.as_str()), (9, "sari"));
        assert_eq!(add_from_csv(&mut entries, csv), Ok(0));
    }

    #[test]
    fn other_files_are_refused() {
        let mut entries = Vec::new();
        assert!(add_from_csv(&mut entries, "nama,harga\nroti,5000\n").is_err());
        assert!(add_from_csv(&mut entries, "").is_err());
        assert!(entries.is_empty());
    }
}
