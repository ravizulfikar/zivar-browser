//! Encryption for the vault and for what goes to other devices.

use aes_gcm::{
    Aes256Gcm, Nonce,
    aead::{Aead, KeyInit},
};
use hmac::{Hmac, Mac};
use pbkdf2::{Algorithm, Params, pbkdf2_hmac_with_params};
use sha2::Sha256;

pub fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).map_err(|_| "Encryption failed".to_string())?;
    Ok(bytes)
}

/// A key from a password. It takes 600,000 rounds, which makes guessing the password expensive.
pub fn slow_key(password: &str, salt: &[u8]) -> [u8; 32] {
    let mut key = [0; 32];
    pbkdf2_hmac_with_params(password.as_bytes(), salt, Algorithm::Pbkdf2Sha256, Params::RECOMMENDED, &mut key);
    key
}

/// A key for one use, made from a slow one. The slow key cannot be found from it.
pub fn key_for(slow: &[u8; 32], usage: &str) -> [u8; 32] {
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(slow).expect("any length will do");
    mac.update(usage.as_bytes());
    mac.finalize().into_bytes().into()
}

/// The nonce, then the encrypted bytes.
pub fn seal(key: &[u8; 32], bytes: &[u8]) -> Result<Vec<u8>, String> {
    let nonce = random::<12>()?;
    let sealed = Aes256Gcm::new_from_slice(key)
        .ok()
        .and_then(|cipher| cipher.encrypt(&Nonce::from(nonce), bytes).ok())
        .ok_or("Encryption failed")?;
    Ok([&nonce[..], &sealed].concat())
}

/// `None` when the key is another one or the bytes were changed.
pub fn open(key: &[u8; 32], sealed: &[u8]) -> Option<Vec<u8>> {
    let (nonce, sealed) = sealed.split_first_chunk::<12>()?;
    Aes256Gcm::new_from_slice(key).ok()?.decrypt(&Nonce::from(*nonce), sealed).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changed_bytes_do_not_open() {
        let key = random().unwrap();
        let mut sealed = seal(&key, b"rahasia").unwrap();
        assert_eq!(open(&key, &sealed).unwrap(), b"rahasia");
        assert!(open(&random().unwrap(), &sealed).is_none());
        sealed[14] ^= 1;
        assert!(open(&key, &sealed).is_none() && open(&key, b"short").is_none());
    }

    #[test]
    fn the_same_password_with_another_salt_is_another_key() {
        let key = slow_key("utama", b"satu");
        assert_eq!(key, slow_key("utama", b"satu"));
        assert_ne!(key, slow_key("utama", b"dua"));
        // From another implementation, so that later versions keep opening the same files.
        let start: String = key[..8].iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(start, "05d0d50eb0b6a1a5");
    }
}
