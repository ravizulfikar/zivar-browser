//! Copies passwords. Windows can keep what is copied in its clipboard history and send it to other
//! devices of the person's Microsoft account, so a password is marked as not meant for either.

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardSequenceNumber, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::core::{PCWSTR, w};

const UNICODE_TEXT: u32 = 13;
/// How long the password can be pasted.
const STAYS: Duration = Duration::from_secs(60);

/// Puts a password on the clipboard and takes it away again, unless something else was copied.
pub fn copy_password(window: isize, password: &str) -> windows::core::Result<()> {
    copy_for(window, password, STAYS)
}

fn copy_for(window: isize, password: &str, stays: Duration) -> windows::core::Result<()> {
    static COPIED: AtomicU32 = AtomicU32::new(0);
    let units: Vec<u8> = password.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    let is_marked = with_clipboard(window, || {
        // The marks go first, so that the password is never there without them.
        for mark in [
            w!("ExcludeClipboardContentFromMonitorProcessing"),
            w!("CanIncludeInClipboardHistory"),
            w!("CanUploadToCloudClipboard"),
        ] {
            put(format(mark), &0u32.to_le_bytes())?;
        }
        put(UNICODE_TEXT, &units)
    });
    is_marked?;
    let copied = unsafe { GetClipboardSequenceNumber() };
    COPIED.store(copied, Ordering::Relaxed);
    std::thread::spawn(move || {
        std::thread::sleep(stays);
        if COPIED.load(Ordering::Relaxed) == copied && unsafe { GetClipboardSequenceNumber() } == copied {
            let _ = with_clipboard(0, || Ok(()));
        }
    });
    Ok(())
}

fn format(name: PCWSTR) -> u32 {
    unsafe { RegisterClipboardFormatW(name) }
}

/// Empties the clipboard, then fills it.
fn with_clipboard(window: isize, fill: impl FnOnce() -> windows::core::Result<()>) -> windows::core::Result<()> {
    let window = (window != 0).then_some(HWND(window as *mut _));
    unsafe {
        // Another program may still have it open.
        let mut opened = OpenClipboard(window);
        for _ in 0..10 {
            if opened.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
            opened = OpenClipboard(window);
        }
        opened?;
        let result = EmptyClipboard().and_then(|()| fill());
        if result.is_err() {
            let _ = EmptyClipboard();
        }
        let _ = CloseClipboard();
        result
    }
}

fn put(format: u32, bytes: &[u8]) -> windows::core::Result<()> {
    unsafe {
        let memory: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
        let start = GlobalLock(memory);
        if start.is_null() {
            let error = windows::core::Error::from_thread();
            let _ = GlobalFree(Some(memory));
            return Err(error);
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), start.cast(), bytes.len());
        let _ = GlobalUnlock(memory);
        // From here on the memory belongs to Windows, unless this fails.
        SetClipboardData(format, Some(HANDLE(memory.0))).map(|_| ()).inspect_err(|_| {
            let _ = GlobalFree(Some(memory));
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::c_void;
    use windows::Win32::System::DataExchange::{GetClipboardData, IsClipboardFormatAvailable};

    #[link(name = "user32")]
    unsafe extern "system" {
        fn CreateWindowStationW(name: PCWSTR, flags: u32, access: u32, security: *const c_void) -> *mut c_void;
        fn SetProcessWindowStation(station: *mut c_void) -> i32;
    }

    fn copied() -> Option<String> {
        unsafe {
            OpenClipboard(None).ok()?;
            let text = GetClipboardData(UNICODE_TEXT).ok().map(|data| {
                let start = GlobalLock(HGLOBAL(data.0)).cast::<u16>();
                let text = PCWSTR(start).to_string().unwrap();
                let _ = GlobalUnlock(HGLOBAL(data.0));
                text
            });
            let _ = CloseClipboard();
            text
        }
    }

    #[test]
    fn a_password_is_marked_and_goes_away_again() {
        // A window station has a clipboard of its own, so the one of the person stays as it is.
        const ALL_ACCESS: u32 = 0x37f;
        unsafe {
            let station = CreateWindowStationW(PCWSTR::null(), 0, ALL_ACCESS, std::ptr::null());
            assert!(!station.is_null() && SetProcessWindowStation(station) != 0);
        }
        copy_for(0, "rahasia é", Duration::from_millis(300)).unwrap();
        assert_eq!(copied().as_deref(), Some("rahasia é"));
        for mark in [w!("ExcludeClipboardContentFromMonitorProcessing"), w!("CanIncludeInClipboardHistory"), w!("CanUploadToCloudClipboard")] {
            assert!(unsafe { IsClipboardFormatAvailable(format(mark)) }.is_ok());
        }
        std::thread::sleep(Duration::from_millis(700));
        assert_eq!(copied(), None);
    }
}
