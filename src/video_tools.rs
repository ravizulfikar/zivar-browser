//! The programs that get videos: yt-dlp knows the websites, Deno runs the scripts of YouTube
//! for it, and FFmpeg puts sound and picture together. They are not part of Zivar. It
//! gets them from GitHub once the person agrees, and they only run while a video needs them.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::{storage, update};

/// What the three need to download, for the question to the person.
pub const DOWNLOAD_MB: u32 = 100;
const LARGEST: u64 = 100 * 1024 * 1024;
/// Websites change often, and yt-dlp follows them with new versions.
const WEEK: u64 = 7 * 24 * 3600;
/// How soon a video that does not work may be a reason to look for a new version again.
const HALF_DAY: u64 = 12 * 3600;

const DAY: std::time::Duration = std::time::Duration::from_secs(24 * 3600);

struct Source {
    /// Where the release is, on the website as well as in the interface of GitHub.
    project: &'static str,
    release: &'static str,
    asset: &'static str,
    /// The program inside its own folder.
    program: &'static str,
}

const YT_DLP: Source =
    Source { project: "yt-dlp/yt-dlp", release: "latest", asset: "yt-dlp_win.zip", program: "yt-dlp.exe" };
/// QuickJS is much smaller, but takes 13 seconds longer for each video of YouTube.
const DENO: Source =
    Source { project: "denoland/deno", release: "latest", asset: "deno-x86_64-pc-windows-msvc.zip", program: "deno.exe" };
const FFMPEG: Source =
    Source { project: "eugeneware/ffmpeg-static", release: "tags/b6.1.1", asset: "ffmpeg-win32-x64.gz", program: "ffmpeg.exe" };

/// Where the programs are, ready to be started.
#[derive(Debug, Clone, PartialEq)]
pub struct Tools {
    pub yt_dlp: PathBuf,
    /// The folder with FFmpeg.
    pub ffmpeg: PathBuf,
    /// What runs scripts for yt-dlp, as `name:path`.
    pub scripts: String,
}

/// Which versions are in use, by the names of their folders.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Record {
    yt_dlp: String,
    deno: String,
    ffmpeg: String,
    /// When yt-dlp was last compared with its newest version, in seconds since 1970.
    checked: u64,
}

/// Only one thread at a time changes the programs.
static CHANGING: Mutex<()> = Mutex::new(());

pub fn dir() -> PathBuf {
    storage::app_data_dir().join("video-tools")
}

fn read_record(dir: &Path) -> Record {
    fs::read(dir.join("tools.json")).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

fn write_record(dir: &Path, record: &Record) -> Result<(), String> {
    let text = serde_json::to_vec(record).map_err(|err| err.to_string())?;
    let draft = dir.join("tools.tmp");
    fs::write(&draft, text).and_then(|()| fs::rename(&draft, dir.join("tools.json"))).map_err(cannot_save)
}

fn cannot_save(error: std::io::Error) -> String {
    format!("Could not save the additional tools on this computer. ({error})")
}

/// The programs, when all of them are there.
pub fn find() -> Option<Tools> {
    #[cfg(target_os = "windows")]
    return find_in(&dir());
    #[cfg(not(target_os = "windows"))]
    find_installed()
}

#[cfg(any(target_os = "windows", test))]
fn find_in(dir: &Path) -> Option<Tools> {
    let record = read_record(dir);
    let program = |folder: &str, source: &Source| {
        Some(dir.join(folder).join(source.program)).filter(|path| !folder.is_empty() && path.is_file())
    };
    Some(Tools {
        yt_dlp: program(&record.yt_dlp, &YT_DLP)?,
        ffmpeg: program(&record.ffmpeg, &FFMPEG)?.parent()?.to_path_buf(),
        scripts: format!("deno:{}", program(&record.deno, &DENO)?.display()),
    })
}

/// Other systems have their own way to install these, so Zivar uses what is there.
#[cfg(not(target_os = "windows"))]
fn find_installed() -> Option<Tools> {
    let find = |name: &str| std::env::split_paths(&std::env::var_os("PATH")?).map(|dir| dir.join(name)).find(|path| path.is_file());
    let scripts = [("deno", "deno"), ("node", "node"), ("quickjs", "qjs")]
        .into_iter()
        .find_map(|(kind, name)| Some(format!("{kind}:{}", find(name)?.display())));
    Some(Tools { yt_dlp: find("yt-dlp")?, ffmpeg: find("ffmpeg")?.parent()?.to_path_buf(), scripts: scripts.unwrap_or_default() })
}

/// Whether Zivar can get the programs by itself.
pub fn can_install() -> bool {
    cfg!(target_os = "windows")
}

/// One of the programs, as the page about Zivar shows it.
#[derive(Debug, PartialEq, Serialize)]
pub struct Tool {
    pub name: &'static str,
    /// `None` while it is not there.
    pub version: Option<String>,
}

pub fn list() -> Vec<Tool> {
    let tools = [("yt-dlp", YT_DLP), ("Deno", DENO), ("FFmpeg", FFMPEG)];
    if !can_install() {
        // Other systems know the versions themselves.
        let is_there = |source: &Source| {
            let name = source.program.trim_end_matches(".exe");
            std::env::var_os("PATH").is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(name).is_file()))
        };
        return tools.into_iter().map(|(name, source)| Tool { name, version: is_there(&source).then(String::new) }).collect();
    }
    list_in(&dir())
}

fn list_in(dir: &Path) -> Vec<Tool> {
    let record = read_record(dir);
    let version = |folder: &str, source: &Source| {
        let is_there = !folder.is_empty() && dir.join(folder).join(source.program).is_file();
        let version = folder.strip_prefix(source.program.trim_end_matches(".exe"))?.trim_start_matches(['-', 'v', 'b']);
        is_there.then(|| version.to_string())
    };
    vec![
        Tool { name: "yt-dlp", version: version(&record.yt_dlp, &YT_DLP) },
        Tool { name: "Deno", version: version(&record.deno, &DENO) },
        Tool { name: "FFmpeg", version: version(&record.ffmpeg, &FFMPEG) },
    ]
}

/// Takes the programs off this computer. Nobody has to keep them.
pub fn remove() -> Result<(), String> {
    let _changing = CHANGING.lock();
    remove_in(&dir())
}

fn remove_in(dir: &Path) -> Result<(), String> {
    let record = read_record(dir);
    for folder in [&record.yt_dlp, &record.deno, &record.ffmpeg].into_iter().filter(|folder| !folder.is_empty()) {
        match fs::remove_dir_all(dir.join(folder)) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => return Err(format!("Could not remove the additional tools. ({err})")),
            _ => {}
        }
    }
    let _ = fs::remove_dir_all(dir.join("cache"));
    write_record(dir, &Record::default())
}

/// Gets the programs that are missing. `progress` hears a percentage.
pub fn install(progress: &dyn Fn(u32)) -> Result<Tools, String> {
    let _changing = CHANGING.lock();
    let dir = dir();
    fs::create_dir_all(&dir).map_err(cannot_save)?;
    let agent = update::http_agent();
    let mut record = read_record(&dir);
    let is_there = |folder: &str, source: &Source| !folder.is_empty() && dir.join(folder).join(source.program).is_file();
    let mut missing = Vec::new();
    for (folder, source) in [(&mut record.yt_dlp, YT_DLP), (&mut record.deno, DENO), (&mut record.ffmpeg, FFMPEG)] {
        if !is_there(folder, &source) {
            let release = release_of(&agent, &source)?;
            missing.push((folder, source, release));
        }
    }
    let size = |release: &update::Release, source: &Source| asset_of(release, source).map_or(0, |asset| asset.size);
    let total: u64 = missing.iter().map(|(_, source, release)| size(release, source)).sum();
    let mut before = 0;
    for (folder, source, release) in missing {
        let share = |received: u64| progress(((before + received) * 100 / total.max(1)).min(99) as u32);
        *folder = get(&agent, &dir, &source, &release, &share)?;
        before += size(&release, &source);
    }
    record.checked = storage::now_secs();
    write_record(&dir, &record)?;
    find().ok_or_else(|| "The additional tools did not arrive complete. Try again.".to_string())
}

/// Gets a new version of yt-dlp when there is one and the last look was some time ago. Tells
/// whether there is another version now.
pub fn renew(is_needed: bool) -> bool {
    if !can_install() {
        return false;
    }
    let _changing = CHANGING.lock();
    let dir = dir();
    let mut record = read_record(&dir);
    let age = storage::now_secs().saturating_sub(record.checked);
    if record.yt_dlp.is_empty() || age < if is_needed { HALF_DAY } else { WEEK } {
        return false;
    }
    let agent = update::http_agent();
    let Ok(release) = release_of(&agent, &YT_DLP) else { return false };
    let is_new = folder_of(&YT_DLP, &release) != record.yt_dlp;
    if is_new {
        let Ok(folder) = get(&agent, &dir, &YT_DLP, &release, &|_| {}) else { return false };
        record.yt_dlp = folder;
    }
    record.checked = storage::now_secs();
    write_record(&dir, &record).is_ok() && is_new
}

/// Removes versions that are no longer in use, and what stopped programs left behind.
pub fn clean_up() {
    let _changing = CHANGING.lock();
    let dir = dir();
    let record = read_record(&dir);
    let Ok(entries) = fs::read_dir(&dir) else { return };
    for entry in entries.flatten().filter(|entry| entry.path().is_dir()) {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name != "cache" && ![&record.yt_dlp, &record.deno, &record.ffmpeg].contains(&&name) {
            // Another Zivar may be busy with it.
            let is_recent = entry.metadata().and_then(|data| data.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|age| age < DAY));
            if is_recent && (name.starts_with("run-") || name.ends_with(".new")) {
                continue;
            }
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

fn release_of(agent: &ureq::Agent, source: &Source) -> Result<update::Release, String> {
    update::release_at(agent, &format!("https://api.github.com/repos/{}/releases/{}", source.project, source.release))
}

fn asset_of<'a>(release: &'a update::Release, source: &Source) -> Option<&'a update::Asset> {
    release.assets.iter().find(|asset| asset.name == source.asset)
}

fn folder_of(source: &Source, release: &update::Release) -> String {
    let name = source.program.trim_end_matches(".exe");
    let version: String = release.tag_name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' { c } else { '_' }).collect();
    format!("{name}-{version}")
}

/// Downloads a program into a folder of its own, and returns the name of the folder.
fn get(agent: &ureq::Agent, dir: &Path, source: &Source, release: &update::Release, progress: &dyn Fn(u64)) -> Result<String, String> {
    let asset = asset_of(release, source)
        .ok_or_else(|| format!("{} has no version for this computer at the moment. Try again later.", source.project))?;
    let downloads = format!("https://github.com/{}/releases/download/", source.project);
    let hash = update::expected_hash(asset, &downloads, LARGEST)?;
    let name = folder_of(source, release);
    // Only a complete folder gets its name.
    let draft = dir.join(format!("{name}.new"));
    let _ = fs::remove_dir_all(&draft);
    fs::create_dir_all(&draft).map_err(cannot_save)?;
    let file = draft.join(source.asset);
    let result = update::download(agent, asset, hash, &file, progress).and_then(|()| unpack(&file, &draft.join(source.program)));
    if let Err(message) = result {
        let _ = fs::remove_dir_all(&draft);
        return Err(message);
    }
    let folder = dir.join(&name);
    let _ = fs::remove_dir_all(&folder);
    fs::rename(&draft, &folder).map_err(cannot_save)?;
    Ok(name)
}

/// Takes the program out of the file that its project offers.
fn unpack(file: &Path, program: &Path) -> Result<(), String> {
    match file.extension().and_then(|extension| extension.to_str()) {
        Some("gz") => {
            let packed = fs::File::open(file).map_err(cannot_save)?;
            let mut target = fs::File::create(program).map_err(cannot_save)?;
            std::io::copy(&mut flate2::read::GzDecoder::new(std::io::BufReader::new(packed)), &mut target).map_err(cannot_save)?;
        }
        Some("zip") => unzip(file)?,
        _ => return Err("The additional tools came in a form that Zivar does not know.".into()),
    }
    let _ = fs::remove_file(file);
    if program.is_file() { Ok(()) } else { Err("The additional tools did not arrive complete. Try again.".into()) }
}

/// Windows brings a program that unpacks these since 2018.
fn unzip(file: &Path) -> Result<(), String> {
    let system = std::env::var_os("SystemRoot").map(|root| PathBuf::from(root).join("System32").join("tar.exe"));
    let program = system.filter(|path| path.is_file()).unwrap_or_else(|| "tar".into());
    let mut command = std::process::Command::new(program);
    command.arg("-xf").arg(file).arg("-C").arg(file.parent().unwrap_or(Path::new("")));
    #[cfg(target_os = "windows")]
    std::os::windows::process::CommandExt::creation_flags(&mut command, crate::video::NO_WINDOW);
    match command.status() {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("Windows could not unpack the additional tools ({status}).")),
        Err(err) => Err(format!("Windows could not unpack the additional tools ({err}).")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zivar-tools-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn programs_count_only_when_all_are_there() {
        let dir = folder("find");
        let record = Record { yt_dlp: "yt-dlp-1".into(), deno: "deno-2".into(), ffmpeg: "ffmpeg-3".into(), checked: 1 };
        write_record(&dir, &record).unwrap();
        for (folder, program) in [("yt-dlp-1", "yt-dlp.exe"), ("deno-2", "deno.exe"), ("ffmpeg-3", "ffmpeg.exe")] {
            assert_eq!(find_in(&dir), None);
            fs::create_dir(dir.join(folder)).unwrap();
            fs::write(dir.join(folder).join(program), "").unwrap();
        }
        let tools = find_in(&dir).unwrap();
        assert_eq!(tools.ffmpeg, dir.join("ffmpeg-3"));
        assert_eq!(tools.scripts, format!("deno:{}", dir.join("deno-2").join("deno.exe").display()));
        let versions = |dir: &Path| list_in(dir).into_iter().map(|tool| tool.version).collect::<Vec<_>>();
        assert_eq!(versions(&dir), ["1", "2", "3"].map(|version| Some(version.to_string())));
        remove_in(&dir).unwrap();
        assert_eq!((find_in(&dir), versions(&dir)), (None, vec![None; 3]));
        assert!(!dir.join("deno-2").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_packed_program_is_unpacked() {
        let dir = folder("unpack");
        let packed = dir.join("a.gz");
        let mut writer = flate2::write::GzEncoder::new(fs::File::create(&packed).unwrap(), Default::default());
        writer.write_all(b"program").unwrap();
        writer.finish().unwrap();
        unpack(&packed, &dir.join("a.exe")).unwrap();
        assert_eq!(fs::read(dir.join("a.exe")).unwrap(), b"program");
        assert!(!packed.exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
