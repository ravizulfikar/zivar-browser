use crate::{connection, storage};
use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Nonce,
};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NONCE_COUNTER: AtomicU64 = AtomicU64::new(1);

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

fn derive_key(master: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(master.as_bytes());
    hasher.update(b":zivar-vault-v1");
    let res = hasher.finalize();
    let mut key = [0u8; 32];
    key.copy_from_slice(&res);
    key
}

fn next_nonce() -> [u8; 12] {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = NONCE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut hasher = Sha256::new();
    hasher.update(nanos.to_le_bytes());
    hasher.update(std::process::id().to_le_bytes());
    hasher.update(seq.to_le_bytes());
    let digest = hasher.finalize();
    let mut nonce = [0u8; 12];
    nonce.copy_from_slice(&digest[..12]);
    nonce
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

    let encoded = fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let raw = STANDARD
        .decode(encoded.trim())
        .map_err(|_| "Corrupted vault file".to_string())?;
    if raw.len() < 13 {
        return Err("Corrupted vault file".to_string());
    }

    let (nonce_bytes, ciphertext) = raw.split_at(12);
    let key = derive_key(master);
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| e.to_string())?;
    let nonce_arr: [u8; 12] = nonce_bytes
        .try_into()
        .map_err(|_| "Invalid nonce".to_string())?;
    let nonce = Nonce::from(nonce_arr);
    let plaintext = cipher
        .decrypt(&nonce, ciphertext)
        .map_err(|_| "Wrong master password".to_string())?;

    let entries: Vec<VaultEntry> =
        serde_json::from_slice(&plaintext).map_err(|_| "Invalid vault data".to_string())?;
    Ok(entries)
}

pub fn save_vault(master: &str, entries: &[VaultEntry]) -> Result<(), String> {
    let json = serde_json::to_vec(entries).map_err(|e| e.to_string())?;
    let key = derive_key(master);
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| e.to_string())?;
    let nonce_bytes = next_nonce();
    let nonce = Nonce::from(nonce_bytes);
    let ciphertext = cipher
        .encrypt(&nonce, json.as_ref())
        .map_err(|_| "Encryption failed".to_string())?;

    let mut payload = Vec::with_capacity(12 + ciphertext.len());
    payload.extend_from_slice(&nonce_bytes);
    payload.extend_from_slice(&ciphertext);

    // Writing beside the file first keeps the old passwords if the computer stops halfway.
    let path = vault_file_path();
    let unfinished = path.with_extension("enc.tmp");
    fs::write(&unfinished, STANDARD.encode(payload)).map_err(|e| e.to_string())?;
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
