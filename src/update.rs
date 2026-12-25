//! Updates Zivar from its releases on GitHub. The person starts it from the About page: Zivar
//! downloads the installer of the newest release and lets it replace the program files while
//! the browser stays open. The new version runs after a restart.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::storage;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Where the person can download Zivar by hand.
pub const RELEASES_PAGE: &str = "https://github.com/ravizulfikar/zivar-browser/releases/latest";
/// Started with this, Zivar opens the tabs of the last session whatever the settings say.
pub const RESTORE_ARG: &str = "--restore-session";

/// A build for tests can look for updates on another server. It is set while compiling, so
/// nothing on the person's computer can redirect the updates of a released Zivar.
const FEED: &str = match option_env!("ZIVAR_UPDATE_FEED") {
    Some(url) => url,
    None => "https://api.github.com/repos/ravizulfikar/zivar-browser/releases/latest",
};
const DOWNLOADS: &str = match option_env!("ZIVAR_UPDATE_DOWNLOADS") {
    Some(url) => url,
    None => "https://github.com/ravizulfikar/zivar-browser/releases/download/",
};
const INSTALLER: &str = "ZivarBrowserSetup.exe";
const MAX_INSTALLER_SIZE: u64 = 200 * 1024 * 1024;

/// What the About page shows.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "phase", rename_all = "camelCase")]
pub enum State {
    Checking,
    /// This is the newest version.
    Latest,
    /// There is a newer version, but this copy of Zivar cannot install it by itself.
    Available { version: String },
    Downloading { version: String, received: u64, total: u64 },
    Installing { version: String, percent: u32 },
    /// The new version is in place and runs after a restart.
    Ready { version: String },
    Failed { message: String },
}

#[derive(Deserialize)]
pub struct Release {
    pub tag_name: String,
    pub assets: Vec<Asset>,
}

#[derive(Deserialize)]
pub struct Asset {
    pub name: String,
    pub size: u64,
    digest: Option<String>,
    browser_download_url: String,
}

static RUNNING: AtomicBool = AtomicBool::new(false);
/// The installer that replaced the program files and still has to finish after Zivar closes.
static INSTALLED: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Looks for a newer version and installs it, on a thread of its own. Does nothing while an
/// earlier call is still busy or its update waits for the restart.
pub fn start(report: impl Fn(State) + Send + 'static) {
    if installed().is_some() || RUNNING.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(move || {
        let last = run(&report).unwrap_or_else(|message| State::Failed { message });
        RUNNING.store(false, Ordering::Release);
        report(last);
    });
}

fn run(report: &impl Fn(State)) -> Result<State, String> {
    report(State::Checking);
    let agent = http_agent();
    let release = release_at(&agent, FEED)?;
    let version = release.tag_name.trim_start_matches('v').to_string();
    if !is_newer(&version, VERSION) {
        return Ok(State::Latest);
    }
    if !runs_installed() {
        return Ok(State::Available { version });
    }
    let asset = release.assets.iter().find(|a| a.name == INSTALLER).ok_or_else(|| {
        format!("Zivar {version} is out, but its installer for Windows is not ready yet. Try again later.")
    })?;

    let hash = expected_hash(asset, DOWNLOADS, MAX_INSTALLER_SIZE)?;

    let folder = download_dir();
    let installer = folder.join(INSTALLER);
    fs::create_dir_all(&folder).map_err(cannot_save)?;
    let saved = download(&agent, asset, hash, &installer, &|received| {
        report(State::Downloading { version: version.clone(), received, total: asset.size });
    });
    if let Err(message) = saved.and_then(|()| {
        install(&installer, &|percent| {
            report(State::Installing { version: version.clone(), percent });
        })
    }) {
        let _ = fs::remove_file(&installer);
        return Err(message);
    }
    if let Ok(mut waiting) = INSTALLED.lock() {
        *waiting = Some(installer);
    }
    Ok(State::Ready { version })
}

fn installed() -> Option<PathBuf> {
    INSTALLED.lock().ok()?.clone()
}

pub fn http_agent() -> ureq::Agent {
    // ureq picks its own TLS library unless told otherwise, and Zivar does not include that.
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        // Trusts what the computer trusts, so Zivar also updates behind a company proxy.
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    let config = ureq::config::Config::builder()
        .tls_config(tls)
        .user_agent(format!("Zivar-Browser/{VERSION}"))
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_per_read(Some(Duration::from_secs(30)));
    crate::api_connect::agent(config)
}

pub fn release_at(agent: &ureq::Agent, address: &str) -> Result<Release, String> {
    let response = agent
        .get(address)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(explain)?;
    serde_json::from_reader(response.into_body().into_reader())
        .map_err(|e| format!("GitHub sent an answer that Zivar does not understand ({e})."))
}

fn explain(error: ureq::Error) -> String {
    match error {
        // GitHub limits how often one internet connection may ask.
        ureq::Error::StatusCode(403 | 429) => {
            "GitHub received too many requests from your network. Try again in an hour.".into()
        }
        ureq::Error::StatusCode(code) => {
            format!("GitHub could not answer (error {code}). Try again later.")
        }
        other => format!("Could not reach GitHub. Check your internet connection and try again. ({other})"),
    }
}

fn cannot_save(error: io::Error) -> String {
    format!("Could not save the download on this computer. ({error})")
}

/// Compares versions such as 0.10.0 by number. A version that is not three numbers is never
/// newer, so an unusual release name cannot start an update.
fn is_newer(candidate: &str, current: &str) -> bool {
    let numbers = |version: &str| -> Option<[u32; 3]> {
        let parts: Result<Vec<u32>, _> = version.split('.').map(str::parse).collect();
        parts.ok()?.try_into().ok()
    };
    matches!((numbers(candidate), numbers(current)), (Some(new), Some(old)) if new > old)
}

/// Returns the SHA-256 that a file must have, or refuses a release that does not say. The file has
/// to come from an address that starts with `source`.
pub fn expected_hash<'a>(asset: &'a Asset, source: &str, largest: u64) -> Result<&'a str, String> {
    asset
        .digest
        .as_deref()
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .filter(|_| asset.browser_download_url.starts_with(source))
        .filter(|_| (1..=largest).contains(&asset.size))
        .ok_or_else(|| "Zivar could not verify the download, so nothing was installed.".into())
}

/// Saves a file of a release and makes sure it is exactly the one that GitHub describes.
pub fn download(
    agent: &ureq::Agent,
    asset: &Asset,
    expected: &str,
    target: &Path,
    progress: &dyn Fn(u64),
) -> Result<(), String> {
    progress(0);
    let response = agent.get(&asset.browser_download_url).call().map_err(explain)?;
    let mut body = response.into_body().into_reader().take(asset.size + 1);
    let mut file = fs::File::create(target).map_err(cannot_save)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    let mut received = 0;
    loop {
        let count = body.read(&mut buffer).map_err(|e| {
            format!("The download stopped. Check your internet connection and try again. ({e})")
        })?;
        if count == 0 {
            break;
        }
        file.write_all(&buffer[..count]).map_err(cannot_save)?;
        hash.update(&buffer[..count]);
        let before = received * 100 / asset.size;
        received += count as u64;
        if received * 100 / asset.size != before {
            progress(received.min(asset.size));
        }
    }
    file.sync_all().map_err(cannot_save)?;
    let actual: String = hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
    if received != asset.size || !actual.eq_ignore_ascii_case(expected) {
        return Err("The download was damaged, so nothing was installed. Try again.".into());
    }
    Ok(())
}

fn download_dir() -> PathBuf {
    storage::app_data_dir().join("update")
}

/// Deletes what an earlier update left. Another Zivar may be downloading or finishing one at
/// this moment, so a recent folder stays.
pub fn clean_up() {
    let folder = download_dir();
    let old = fs::metadata(folder.join(INSTALLER))
        .and_then(|file| file.modified())
        .is_ok_and(|at| at.elapsed().is_ok_and(|age| age > Duration::from_secs(3600)));
    if old {
        let _ = fs::remove_dir_all(folder);
    }
}

/// The installer always writes to the same folder. A Zivar that runs from elsewhere would
/// install a second copy and then restart into the wrong one.
#[cfg(target_os = "windows")]
fn runs_installed() -> bool {
    let installed = std::env::var_os("LOCALAPPDATA")
        .map(|dir| PathBuf::from(dir).join("Zivar Browser").join("zivar-browser.exe"));
    match (std::env::current_exe(), installed) {
        (Ok(here), Some(installed)) => here.as_os_str().eq_ignore_ascii_case(installed.as_os_str()),
        _ => false,
    }
}

#[cfg(not(target_os = "windows"))]
fn runs_installed() -> bool {
    false
}

/// Runs the installer beside the open browser. It writes a percentage per line, and a line
/// that starts with "error: " when it fails.
fn install(installer: &Path, progress: &dyn Fn(u32)) -> Result<(), String> {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};

    progress(0);
    let mut setup = Command::new(installer)
        .arg("/update")
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Windows did not start the installer. ({e})"))?;
    let mut problem = None;
    for line in setup.stdout.take().map(BufReader::new).into_iter().flat_map(BufRead::lines).map_while(Result::ok) {
        if let Some(message) = line.strip_prefix("error: ") {
            problem = Some(message.to_string());
        } else if let Ok(percent) = line.trim().parse::<u32>() {
            progress(percent.min(100));
        }
    }
    match setup.wait() {
        Ok(status) if status.success() => Ok(()),
        _ => Err(problem.unwrap_or_else(|| "The installer stopped before it was done. Try again.".into())),
    }
}

/// Lets the installer complete an update as soon as this Zivar has closed, and open the new
/// version if `reopen` is set. Without an installed update this does nothing and returns `false`.
#[cfg(target_os = "windows")]
pub fn finish_after_exit(reopen: bool) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};

    let Some(installer) = INSTALLED.lock().ok().and_then(|mut waiting| waiting.take()) else { return false };
    let mut arguments = format!("/finish-update {}", std::process::id());
    if reopen {
        arguments.push_str(" /reopen");
        // The new window belongs to another program, which may not come to the front by itself.
        let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    }
    spawn_without_identity(&installer, &arguments).is_ok()
}

/// Programs that Zivar starts count as part of its Windows package. The installer replaces that
/// package, and Windows closes everything that belongs to it, so the installer must stay out.
#[cfg(target_os = "windows")]
fn spawn_without_identity(program: &Path, arguments: &str) -> windows::core::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
        InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
        PROC_THREAD_ATTRIBUTE_DESKTOP_APP_POLICY, PROCESS_INFORMATION, STARTUPINFOEXW,
        UpdateProcThreadAttribute,
    };
    use windows::core::{PCWSTR, PWSTR};

    static BREAKAWAY_ENABLE_PROCESS_TREE: u32 = 1;

    let path: Vec<u16> = program.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut line: Vec<u16> = "\"".encode_utf16().collect();
    line.extend(program.as_os_str().encode_wide());
    line.extend(format!("\" {arguments}\0").encode_utf16());
    unsafe {
        let mut size = 0;
        // The first call only tells how much room the list needs.
        let _ = InitializeProcThreadAttributeList(None, 1, None, &mut size);
        let mut memory = vec![0usize; size.div_ceil(size_of::<usize>())];
        let list = LPPROC_THREAD_ATTRIBUTE_LIST(memory.as_mut_ptr().cast());
        InitializeProcThreadAttributeList(Some(list), 1, None, &mut size)?;
        let mut startup = STARTUPINFOEXW { lpAttributeList: list, ..Default::default() };
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        let mut process = PROCESS_INFORMATION::default();
        let started = UpdateProcThreadAttribute(
            list,
            0,
            PROC_THREAD_ATTRIBUTE_DESKTOP_APP_POLICY as usize,
            Some((&raw const BREAKAWAY_ENABLE_PROCESS_TREE).cast()),
            size_of::<u32>(),
            None,
            None,
        )
        .and_then(|()| {
            CreateProcessW(
                PCWSTR(path.as_ptr()),
                Some(PWSTR(line.as_mut_ptr())),
                None,
                None,
                false,
                EXTENDED_STARTUPINFO_PRESENT,
                None,
                None,
                &startup.StartupInfo,
                &mut process,
            )
        });
        DeleteProcThreadAttributeList(list);
        started?;
        let _ = CloseHandle(process.hThread);
        let _ = CloseHandle(process.hProcess);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn versions_compare_by_number() {
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(is_newer("1.0.0", "0.99.99"));
        assert!(!is_newer("0.8.0", "0.8.0"));
        assert!(!is_newer("0.7.9", "0.8.0"));
        assert!(!is_newer("0.9.0-beta", "0.8.0"));
        assert!(!is_newer("nightly", "0.8.0"));
    }

    #[test]
    fn state_reaches_the_page_with_its_phase() {
        let state = State::Downloading { version: "0.9.0".into(), received: 1, total: 2 };
        assert_eq!(
            serde_json::to_string(&state).unwrap(),
            r#"{"phase":"downloading","version":"0.9.0","received":1,"total":2}"#
        );
        assert_eq!(serde_json::to_string(&State::Latest).unwrap(), r#"{"phase":"latest"}"#);
    }

    #[test]
    fn https_uses_the_included_tls_library() {
        let agent = http_agent();
        assert_eq!(agent.config().tls_config().provider(), ureq::tls::TlsProvider::NativeTls);
    }

    /// Serves `body` once and returns an asset that points to it.
    fn asset(body: &'static [u8], size: u64) -> Asset {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/setup", server.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut client, _) = server.accept().unwrap();
            let _ = client.read(&mut [0; 2048]);
            let _ = write!(client, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
            let _ = client.write_all(body);
        });
        Asset {
            name: INSTALLER.into(),
            size,
            digest: Some(format!("sha256:{ABC}")),
            browser_download_url: url,
        }
    }

    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn fetch(asset: &Asset, name: &str) -> Result<Vec<u8>, String> {
        let target = std::env::temp_dir().join(format!("zivar-update-{}-{name}", std::process::id()));
        let result = download(&http_agent(), asset, ABC, &target, &|_| {});
        let saved = fs::read(&target).unwrap_or_default();
        let _ = fs::remove_file(target);
        result.map(|()| saved)
    }

    #[test]
    fn a_complete_download_is_accepted() {
        assert_eq!(fetch(&asset(b"abc", 3), "ok").unwrap(), b"abc");
    }

    #[test]
    fn a_changed_or_incomplete_download_is_refused() {
        assert!(fetch(&asset(b"abd", 3), "changed").unwrap_err().contains("damaged"));
        assert!(fetch(&asset(b"abc", 4), "short").unwrap_err().contains("damaged"));
        assert!(fetch(&asset(b"abcd", 3), "long").unwrap_err().contains("damaged"));
    }

    #[test]
    fn only_verifiable_files_from_the_releases_are_downloaded() {
        let mut asset = asset(b"abc", 3);
        assert!(expected_hash(&asset, DOWNLOADS, MAX_INSTALLER_SIZE).is_err());
        asset.browser_download_url = format!("{DOWNLOADS}v9.9.9/{INSTALLER}");
        assert_eq!(expected_hash(&asset, DOWNLOADS, MAX_INSTALLER_SIZE).unwrap(), ABC);
        asset.digest = None;
        assert!(expected_hash(&asset, DOWNLOADS, MAX_INSTALLER_SIZE).is_err());
    }
}
