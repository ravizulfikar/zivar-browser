use crate::storage;
use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Nonce,
};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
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

    fs::write(vault_file_path(), STANDARD.encode(payload)).map_err(|e| e.to_string())
}
