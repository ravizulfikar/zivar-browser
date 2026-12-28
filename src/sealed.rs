//! Files with the person's data, encrypted so that only their account on this computer can read
//! them. A copy of such a file is of no use on another computer or for another account.
//!
//! Callers name a file `data.json`. Where the system can encrypt, `data.enc` is what is written.
//! The other name also keeps earlier versions, which know only the plain file, from replacing the
//! encrypted one with an empty one. Other systems get the plain file, readable only for its owner.

use std::io;
use std::path::{Path, PathBuf};

pub const EXTENSION: &str = "enc";

/// `None` when there is no such file or this account cannot open it. In that case it is kept
/// under another name, because the next save would replace it.
pub fn read(path: &Path) -> Option<Vec<u8>> {
    let target = stored_path(path);
    if target == path {
        return std::fs::read(path).ok();
    }
    match read_patiently(&target) {
        Ok(bytes) => {
            let text = open(&bytes);
            if text.is_none() {
                set_aside(path);
            }
            text
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            let text = std::fs::read(path).ok()?;
            // The plain file goes away only once the encrypted one is known to be good.
            let is_safe = write(path, &text).is_ok()
                && std::fs::read(&target).ok().and_then(|bytes| open(&bytes)).as_deref() == Some(&text[..]);
            if is_safe {
                let _ = std::fs::remove_file(path);
            }
            Some(text)
        }
        Err(_) => None,
    }
}

/// Encrypts what an earlier version left in `folder`, also when nothing asks for it in this run.
pub fn encrypt_plain_files(folder: &Path) {
    for name in ["data.json", "api-client.json", "push.json", "connection.json"] {
        encrypt_plain_file(&folder.join(name));
    }
}

fn encrypt_plain_file(path: &Path) {
    let target = stored_path(path);
    if target == path || !path.exists() {
        return;
    }
    if !target.exists() {
        read(path);
        return;
    }
    // An earlier version ran after this one. What it saved is kept as `data.older.enc`.
    let older = path.with_extension("older.json");
    let Ok(text) = std::fs::read(path) else { return };
    if write(&older, &text).is_ok() && read(&older).as_deref() == Some(&text[..]) {
        let _ = std::fs::remove_file(path);
    }
}

/// Another program, such as a virus scanner, may hold the file for a moment. Giving up at once would
/// look like there is no data, and the next save would make that true.
fn read_patiently(path: &Path) -> io::Result<Vec<u8>> {
    let mut tries = 0;
    loop {
        match std::fs::read(path) {
            Err(err) if err.kind() != io::ErrorKind::NotFound && tries < 20 => tries += 1,
            result => return result,
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// Never falls back to a plain file when the system cannot encrypt.
pub fn write(path: &Path, text: &[u8]) -> io::Result<()> {
    let target = stored_path(path);
    // Writing beside the file first keeps the old data if the computer stops halfway.
    let unfinished = target.with_extension("tmp");
    if target == path {
        write_private(&unfinished, text)?;
    } else {
        let bytes = seal(text).ok_or_else(|| io::Error::other("the system could not encrypt the data"))?;
        std::fs::write(&unfinished, bytes)?;
    }
    std::fs::rename(&unfinished, &target)
}

pub fn remove(path: &Path) {
    let _ = std::fs::remove_file(stored_path(path));
    let _ = std::fs::remove_file(path);
}

/// Keeps a file that cannot be used as `data.damaged.enc`.
pub fn set_aside(path: &Path) {
    let stored = stored_path(path);
    let extension = stored.extension().unwrap_or_default().to_string_lossy().into_owned();
    let _ = std::fs::rename(&stored, stored.with_extension(format!("damaged.{extension}")));
}

/// The file that `path` stands for on this system.
#[cfg(target_os = "windows")]
fn stored_path(path: &Path) -> PathBuf {
    path.with_extension(EXTENSION)
}

#[cfg(not(target_os = "windows"))]
fn stored_path(path: &Path) -> PathBuf {
    path.to_path_buf()
}

#[cfg(target_os = "windows")]
use crate::connection::{protect_bytes as seal, unprotect_bytes as open};

#[cfg(not(target_os = "windows"))]
fn seal(_text: &[u8]) -> Option<Vec<u8>> {
    None
}

#[cfg(not(target_os = "windows"))]
fn open(_bytes: &[u8]) -> Option<Vec<u8>> {
    None
}

/// Windows already keeps other accounts out of the folder. Elsewhere the file has to say so.
#[cfg(unix)]
fn write_private(path: &Path, text: &[u8]) -> io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    // An earlier file would keep its own rights.
    let _ = std::fs::remove_file(path);
    std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?.write_all(text)
}

#[cfg(not(unix))]
fn write_private(path: &Path, text: &[u8]) -> io::Result<()> {
    std::fs::write(path, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zivar-sealed-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn what_is_written_can_be_read_again() {
        let file = temp_dir("again").join("data.json");
        assert_eq!(read(&file), None);
        write(&file, b"satu").unwrap();
        write(&file, b"dua").unwrap();
        assert_eq!(read(&file).unwrap(), b"dua");
        remove(&file);
        assert_eq!(read(&file), None);
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn nothing_readable_stays_on_the_disk() {
        let dir = temp_dir("plain");
        let file = dir.join("data.json");
        std::fs::write(&file, b"https://rahasia.id/").unwrap();
        // The file of an earlier version is encrypted the first time that it is read.
        assert_eq!(read(&file).unwrap(), b"https://rahasia.id/");
        assert!(!file.exists());
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let bytes = std::fs::read(entry.path()).unwrap();
            assert!(!bytes.windows(7).any(|part| part == b"rahasia"), "{:?}", entry.path());
        }
        assert_eq!(read(&file).unwrap(), b"https://rahasia.id/");
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn a_file_of_another_account_is_kept_aside() {
        let dir = temp_dir("foreign");
        let file = dir.join("data.json");
        std::fs::write(dir.join("data.enc"), b"bukan milik akun ini").unwrap();
        assert_eq!(read(&file), None);
        write(&file, b"baru").unwrap();
        assert_eq!(std::fs::read(dir.join("data.damaged.enc")).unwrap(), b"bukan milik akun ini");
        assert_eq!(read(&file).unwrap(), b"baru");
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn a_plain_file_of_an_earlier_version_does_not_replace_the_encrypted_one() {
        let file = temp_dir("older").join("data.json");
        write(&file, b"baru").unwrap();
        std::fs::write(&file, b"kosong").unwrap();
        assert_eq!(read(&file).unwrap(), b"baru");

        encrypt_plain_files(file.parent().unwrap());
        assert!(!file.exists());
        assert_eq!(read(&file).unwrap(), b"baru");
        assert_eq!(read(&file.with_extension("older.json")).unwrap(), b"kosong");
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn plain_files_are_encrypted_without_being_asked_for() {
        let file = temp_dir("start").join("api-client.json");
        std::fs::write(&file, b"token").unwrap();
        encrypt_plain_files(file.parent().unwrap());
        assert!(!file.exists());
        assert_eq!(read(&file).unwrap(), b"token");
    }
}
