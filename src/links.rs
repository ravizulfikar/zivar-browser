//! Links and files that other programs give Zivar to open, because it is the default browser or
//! because the person chose it. A Zivar that is already open gets them as new tabs.

use std::ffi::OsString;
use std::path::Path;

use url::Url;

/// What the installer registers with Windows, see `register_browser` there. All that follows is
/// to be opened, so a link can never pass as an option of Zivar.
const OPEN_ARG: &str = "--open";

/// The options that Zivar was started with.
pub fn options() -> impl Iterator<Item = String> {
    split(std::env::args_os().skip(1)).0.into_iter()
}

/// The addresses that Zivar was started with.
pub fn given() -> Vec<String> {
    let here = std::env::current_dir().unwrap_or_default();
    split(std::env::args_os().skip(1)).1.iter().filter_map(|text| address(text, &here)).collect()
}

fn split(args: impl Iterator<Item = OsString>) -> (Vec<String>, Vec<String>) {
    let (mut options, mut links) = (Vec::new(), Vec::new());
    let mut only_links = false;
    for arg in args {
        let arg = arg.to_string_lossy().into_owned();
        if only_links || !arg.starts_with("--") {
            links.push(arg);
        } else if arg == OPEN_ARG {
            only_links = true;
        } else {
            options.push(arg);
        }
    }
    (options, links)
}

/// Other programs may open websites and files, but not Zivar's own pages or scripts.
fn address(text: &str, folder: &Path) -> Option<String> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if let Ok(url) = Url::parse(text) {
        if matches!(url.scheme(), "http" | "https") && url.has_host() || url.scheme() == "file" {
            return Some(url.to_string());
        }
    }
    let file = folder.join(text);
    file.exists().then(|| Url::from_file_path(file).ok()).flatten().map(|url| url.to_string())
}

#[cfg(target_os = "windows")]
pub use handing::{Inbox, Turn, hand_over};

#[cfg(target_os = "windows")]
mod handing {
    use std::cell::RefCell;
    use std::path::Path;

    use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::DataExchange::COPYDATASTRUCT;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
    use windows::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowW, GetWindowThreadProcessId,
        RegisterClassW, SMTO_NORMAL, SendMessageTimeoutW, WINDOW_EX_STYLE, WM_COPYDATA, WNDCLASSW, WS_POPUP,
    };
    use windows::core::{HSTRING, PCWSTR, w};

    const CLASS: PCWSTR = w!("ZivarBrowserLinks");
    /// Tells our messages from those of other programs.
    const LINKS: usize = 0x5a4c_4e4b;
    const LONGEST_MESSAGE: usize = 1024 * 1024;
    /// A Zivar that is just starting answers once its window is there.
    const PATIENCE_MS: u32 = 20_000;

    type Tell = Box<dyn Fn(Vec<String>)>;

    thread_local! {
        static TELL: RefCell<Option<Tell>> = const { RefCell::new(None) };
    }

    /// Held from looking for an open Zivar until this one can be found itself. Several files opened
    /// together start several Zivars at once, and all but one have to find the first.
    pub struct Turn(HANDLE);

    impl Turn {
        pub fn wait() -> Option<Self> {
            let folder = crate::background::title().to_string();
            // A backslash has a meaning of its own in these names.
            let name = HSTRING::from(format!("Local\\ZivarBrowserLinks {}", folder.replace('\\', "/")));
            unsafe {
                let mutex = CreateMutexW(None, false, &name).ok()?;
                WaitForSingleObject(mutex, PATIENCE_MS);
                Some(Self(mutex))
            }
        }
    }

    impl Drop for Turn {
        fn drop(&mut self) {
            unsafe {
                let _ = ReleaseMutex(self.0);
                let _ = CloseHandle(self.0);
            }
        }
    }

    /// Gives the links to a Zivar that is open. `false` means that there is none to take them.
    pub fn hand_over(links: &[String]) -> bool {
        let Ok(text) = serde_json::to_vec(links) else { return false };
        unsafe {
            let Ok(window) = FindWindowW(CLASS, &crate::background::title()) else { return false };
            let mut id = 0;
            GetWindowThreadProcessId(window, Some(&mut id));
            // The click that started this program gave it the right to come to the front.
            let _ = AllowSetForegroundWindow(id);
            let data = COPYDATASTRUCT { dwData: LINKS, cbData: text.len() as u32, lpData: text.as_ptr().cast_mut().cast() };
            let mut taken = 0;
            let answer = SendMessageTimeoutW(
                window, WM_COPYDATA, WPARAM(0), LPARAM(&raw const data as isize), SMTO_NORMAL, PATIENCE_MS, Some(&mut taken),
            );
            answer.0 != 0 && taken == 1
        }
    }

    /// Receives the links while it exists. Belongs to the thread that made it.
    pub struct Inbox(HWND);

    impl Inbox {
        pub fn new(tell: impl Fn(Vec<String>) + 'static) -> windows::core::Result<Self> {
            TELL.set(Some(Box::new(tell)));
            unsafe {
                let program = GetModuleHandleW(None)?.into();
                RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(receive), hInstance: program, lpszClassName: CLASS, ..Default::default() });
                CreateWindowExW(WINDOW_EX_STYLE(0), CLASS, &crate::background::title(), WS_POPUP, 0, 0, 0, 0, None, None, Some(program), None)
                    .map(Self)
            }
        }
    }

    impl Drop for Inbox {
        fn drop(&mut self) {
            TELL.set(None);
            let _ = unsafe { DestroyWindow(self.0) };
        }
    }

    unsafe extern "system" fn receive(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if message != WM_COPYDATA {
            return unsafe { DefWindowProcW(window, message, wparam, lparam) };
        }
        let data = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
        let size = data.cbData as usize;
        if data.dwData != LINKS || data.lpData.is_null() || size > LONGEST_MESSAGE {
            return LRESULT(0);
        }
        let text = unsafe { std::slice::from_raw_parts(data.lpData.cast::<u8>(), size) };
        // Any program can send this, so the links are checked again.
        let links: Vec<String> = serde_json::from_slice::<Vec<String>>(text)
            .unwrap_or_default()
            .iter()
            .filter_map(|link| super::address(link, Path::new("")))
            .collect();
        let is_taken = !links.is_empty()
            && TELL.with_borrow(|tell| tell.as_ref().map(|tell| tell(links)).is_some());
        LRESULT(is_taken.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split_text(args: &[&str]) -> (Vec<String>, Vec<String>) {
        split(args.iter().map(OsString::from))
    }

    #[test]
    fn a_link_never_becomes_an_option() {
        let (options, links) = split_text(&["--restore-session", "--open", "https://a.id/", "--mcp"]);
        assert_eq!(options, ["--restore-session"]);
        assert_eq!(links, ["https://a.id/", "--mcp"]);
        assert_eq!(split_text(&["https://a.id/"]).1, ["https://a.id/"]);
    }

    #[test]
    fn only_websites_and_files_open() {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let open = |text: &str| address(text, here);
        assert_eq!(open("https://zivar.my.id/a?b=c&d=%20#e").as_deref(), Some("https://zivar.my.id/a?b=c&d=%20#e"));
        assert_eq!(open("HTTP://Zivar.my.id").as_deref(), Some("http://zivar.my.id/"));
        assert!(open("Cargo.toml").is_some_and(|url| url.starts_with("file:///") && url.ends_with("/Cargo.toml")));
        assert_eq!(open(&here.join("Cargo.toml").to_string_lossy()), open("Cargo.toml"));
        for refused in ["javascript:alert(1)", "data:text/html,a", "zivar://settings", "rustbrowser://newtab", "missing.html", "--mcp", ""] {
            assert_eq!(open(refused), None, "{refused}");
        }
    }

    #[test]
    fn a_file_name_with_special_characters_keeps_them() {
        let folder = std::env::temp_dir().join(format!("zivar links {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a #1 50%.html"), "").unwrap();
        let url = address("a #1 50%.html", &folder);
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(url.is_some_and(|url| url.ends_with("/a%20%231%2050%25.html")));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn an_open_zivar_takes_the_links() {
        use std::sync::mpsc;
        use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MSG, PM_REMOVE, PeekMessageW};

        let (tell, told) = mpsc::channel();
        let inbox = Inbox::new(move |links| tell.send(links).unwrap()).unwrap();
        let sender = std::thread::spawn(|| {
            let is_taken = hand_over(&["https://a.id/".into(), "javascript:alert(1)".into()]);
            (is_taken, hand_over(&["zivar://settings".into()]))
        });
        while !sender.is_finished() {
            let mut message = MSG::default();
            while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
                unsafe { DispatchMessageW(&message) };
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(sender.join().unwrap(), (true, false));
        assert_eq!(told.try_recv().unwrap(), ["https://a.id/"]);
        drop(inbox);
        assert!(!hand_over(&["https://a.id/".into()]));
    }
}
