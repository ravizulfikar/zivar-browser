//! Videos that a page plays. A plain file goes to the download engine like any other. Everything
//! else, such as streams and YouTube, is found and saved by yt-dlp, which runs only meanwhile.

use std::collections::{BTreeMap, HashSet};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use url::Url;

use crate::download_engine::{self, Login};
use crate::download_rules as rules;
use crate::video_tools::{self, Tools};
use crate::{connection, relay};

/// Keeps a program from opening a console window.
#[cfg(target_os = "windows")]
pub const NO_WINDOW: u32 = 0x0800_0000;
/// Longer names could make the working files too long for Windows.
const LONGEST_NAME: usize = 100;
/// How many streams of a page are looked at to find the right one.
const MAX_STREAMS: usize = 6;
const MAX_HEIGHTS: usize = 8;
const MAX_PLAYLIST: usize = 500;
/// The languages for a whole playlist, whose videos nobody has looked at yet.
const USUAL_SUBTITLES: &str = "id,id-ID,en,en-US,en-GB";

/// What a page tells about the video that the person wants. Pages can make this up, so nothing
/// happens with it before the person has answered.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Asked {
    /// The page with this video, and of the frame that plays it.
    pub page: String,
    pub title: String,
    /// The address of the video itself, when it is a plain file.
    pub src: String,
    /// Streams that the page loaded, the most likely one first.
    pub streams: Vec<String>,
    /// The page around the frame.
    pub frame: String,
}

impl Asked {
    /// Leaves out what is no web address.
    pub fn tidy(mut self) -> Self {
        let is_fine = |address: &String| address.len() < 8192 && Url::parse(address).is_ok_and(|url| matches!(url.scheme(), "http" | "https") && url.has_host());
        self.streams.retain(is_fine);
        self.streams.truncate(MAX_STREAMS);
        for address in [&mut self.page, &mut self.src, &mut self.frame] {
            if !is_fine(address) {
                address.clear();
            }
        }
        if is_stream(&self.src) {
            let src = std::mem::take(&mut self.src);
            self.streams.insert(0, src);
        }
        // The streams of YouTube only work for its own player.
        if is_youtube(&self.page) {
            self.streams.clear();
            self.src.clear();
        }
        self
    }

    /// Where the video may come from. The page itself is always the last one.
    pub fn addresses(&self) -> Vec<String> {
        self.streams.iter().chain([&self.page]).filter(|address| !address.is_empty()).cloned().collect()
    }

    /// The page that the server of the video expects to hear about.
    pub fn referrer(&self) -> &str {
        &self.page
    }

    /// The name of a plain video file.
    pub fn file_name(&self, mime: &str) -> String {
        let from_address = rules::name_from_url(&self.src);
        let extension = match rules::extension(&from_address).to_ascii_lowercase() {
            known if rules::kind_of(&format!("a.{known}")) == "video" => known,
            _ if mime == "video/webm" => "webm".to_string(),
            _ => "mp4".to_string(),
        };
        format!("{}.{extension}", name_of(&self.title, &from_address))
    }
}

fn is_stream(address: &str) -> bool {
    Url::parse(address).is_ok_and(|url| {
        let path = url.path().to_ascii_lowercase();
        path.ends_with(".m3u8") || path.ends_with(".mpd")
    })
}

fn is_youtube(address: &str) -> bool {
    let host = Url::parse(address).ok().and_then(|url| Some(url.host_str()?.to_string())).unwrap_or_default();
    ["youtube.com", "youtube-nocookie.com", "youtu.be"].iter().any(|site| host == *site || host.ends_with(&format!(".{site}")))
}

/// The name of the file without its extension.
fn name_of(title: &str, otherwise: &str) -> String {
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let title = if title.is_empty() { otherwise.rsplit_once('.').map_or(otherwise, |(stem, _)| stem) } else { title.as_str() };
    rules::safe_name(title.chars().take(LONGEST_NAME).collect::<String>().trim())
}

/// One of the ways to save a video.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Choice {
    pub label: String,
    /// What yt-dlp calls it.
    pub format: String,
    /// `m4a` or `mp3` when only the sound is wanted.
    pub sound: String,
    /// In bytes, as far as the website tells. Zero when it does not.
    pub size: u64,
}

impl Choice {
    pub fn extension(&self) -> &str {
        if self.sound.is_empty() { "mp4" } else { &self.sound }
    }
}

/// A video as its website describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    /// The address that it was found at, which is also where it comes from.
    pub address: String,
    pub title: String,
    pub choices: Vec<Choice>,
    /// Whether the website only shows it to the person, or to everyone.
    pub signs_in: bool,
    pub answer: Option<Answer>,
    pub subtitles: Vec<Subtitles>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Subtitles {
    /// What yt-dlp calls the language.
    pub code: String,
    pub name: String,
    /// Written by a program that listened to the video.
    #[serde(rename = "isAutomatic")]
    pub is_automatic: bool,
}

/// What yt-dlp found out about a video, so that a download that starts soon can skip that. It
/// works for some hours. It can hold cookies, so it is only kept for visits as a stranger.
#[derive(Clone, PartialEq)]
pub struct Answer(Arc<[u8]>);

impl std::fmt::Debug for Answer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Answer")
    }
}

/// Everything about a video that a download needs again after a restart.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Plan {
    pub choice: Choice,
    pub signs_in: bool,
    /// The languages of the subtitles to put into the file, with commas between them.
    pub subtitles: String,
    pub automatic_subtitles: bool,
    /// Bytes that are there already.
    pub received: u64,
    #[serde(skip)]
    pub answer: Option<Answer>,
}

// ---- What yt-dlp tells ----

#[derive(Default, Deserialize)]
#[serde(default)]
struct Info {
    title: Option<String>,
    duration: Option<f64>,
    is_live: Option<bool>,
    formats: Option<Vec<Format>>,
    /// The videos of a page that has several.
    entries: Option<Vec<Option<Info>>>,
    /// Languages and the files for each of them.
    subtitles: Option<BTreeMap<String, Vec<Caption>>>,
    automatic_captions: Option<BTreeMap<String, Vec<Caption>>>,
    /// Only for the videos of a playlist.
    url: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Caption {
    name: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Format {
    height: Option<f64>,
    width: Option<f64>,
    ext: Option<String>,
    vcodec: Option<String>,
    acodec: Option<String>,
    tbr: Option<f64>,
    filesize: Option<f64>,
    filesize_approx: Option<f64>,
    /// `true`, `false` or a word in between.
    has_drm: serde_json::Value,
}

impl Format {
    fn has_picture(&self) -> bool {
        self.vcodec.as_deref() != Some("none") && self.ext.as_deref() != Some("mhtml")
    }

    /// Streams do not always say, so only a clear no counts.
    fn has_sound(&self) -> bool {
        self.acodec.as_deref() != Some("none") && self.ext.as_deref() != Some("mhtml")
    }

    fn size(&self, seconds: f64) -> f64 {
        self.filesize.or(self.filesize_approx).unwrap_or(self.tbr.unwrap_or(0.0) * seconds * 125.0)
    }
}

fn read_info(text: &[u8]) -> Result<Info, String> {
    let mut info: Info = serde_json::from_slice(text).map_err(|_| "No video was found on this page".to_string())?;
    if let Some(entries) = info.entries.take() {
        info = entries.into_iter().flatten().next().ok_or("No video was found on this page")?;
    }
    Ok(info)
}

fn choices(info: &Info) -> Result<Vec<Choice>, String> {
    if info.is_live == Some(true) {
        return Err("This is a live broadcast. It can be downloaded once it is over and the website offers it as a video".into());
    }
    let seconds = info.duration.unwrap_or(0.0);
    let all = info.formats.as_deref().unwrap_or_default();
    let formats: Vec<&Format> = all.iter().filter(|format| format.has_drm != true).collect();
    if formats.is_empty() {
        return Err(if all.is_empty() { "No video was found on this page" } else { PROTECTED }.into());
    }
    // Like yt-dlp, which takes a plain file before a stream of the same quality. Only files have an exact size.
    let larger = |a: &&&Format, b: &&&Format| {
        a.filesize.is_some().cmp(&b.filesize.is_some()).then(a.size(seconds).total_cmp(&b.size(seconds)))
    };
    let is_m4a = |format: &Format| format.ext.as_deref() == Some("m4a");
    let sound = formats
        .iter()
        .filter(|format| !format.has_picture() && format.has_sound())
        .max_by(|a, b| is_m4a(a).cmp(&is_m4a(b)).then(larger(a, b)));
    let mut heights: Vec<u64> = formats.iter().filter(|format| format.has_picture()).filter_map(|format| format.height.map(|height| height as u64)).collect();
    heights.sort_unstable_by(|a, b| b.cmp(a));
    heights.dedup();
    let mut result: Vec<Choice> = Vec::new();
    for height in heights.into_iter().filter(|&height| height > 0) {
        let same: Vec<&&Format> = formats.iter().filter(|format| format.has_picture() && format.height.is_some_and(|own| own as u64 == height)).collect();
        // This kind of picture plays everywhere, so `format` below also prefers it.
        let plain = same.iter().filter(|format| format.vcodec.as_deref().is_some_and(|codec| codec.starts_with("avc")));
        let Some(best) = plain.max_by(|a, b| larger(a, b)).or_else(|| same.iter().max_by(|a, b| larger(a, b))) else { continue };
        let extra = if best.has_sound() { 0.0 } else { sound.map_or(0.0, |sound| sound.size(seconds)) };
        // Videos made for phones are higher than wide, and go by their width.
        let lines = same.iter().filter_map(|format| format.width).fold(height as f64, f64::min) as u64;
        let label = match lines {
            4320 => "8K".to_string(),
            2160 => "4K (2160p)".to_string(),
            lines => format!("{lines}p"),
        };
        if result.iter().any(|choice| choice.label == label) {
            continue;
        }
        result.push(Choice {
            label,
            format: format!("bv*[height={height}][vcodec^=avc]+ba[ext=m4a]/bv*[height={height}]+ba[ext=m4a]/bv*[height={height}]+ba/b[height={height}]/bv*[height={height}]"),
            sound: String::new(),
            size: (best.size(seconds) + extra) as u64,
        });
    }
    result.truncate(MAX_HEIGHTS);
    if result.is_empty() && formats.iter().any(|format| format.has_picture()) {
        result.push(Choice { label: "Video".into(), format: "bv*+ba/b/bv*".into(), ..Choice::default() });
    }
    if formats.iter().any(|format| format.has_sound()) {
        let size = sound.map_or(0.0, |sound| sound.size(seconds)) as u64;
        for (label, kind) in [("Sound only, M4A", "m4a"), ("Sound only, MP3", "mp3")] {
            // An MP3 is made anew, so its size is not known.
            let size = if kind == "m4a" { size } else { 0 };
            result.push(Choice { label: label.into(), format: "ba[ext=m4a]/ba/b".into(), sound: kind.into(), size });
        }
    }
    Ok(result)
}

fn subtitles(info: &Info) -> Vec<Subtitles> {
    let read = |list: &Option<BTreeMap<String, Vec<Caption>>>, is_automatic: bool| {
        let entries = list.iter().flatten().filter(|(code, _)| match is_automatic {
            // The others are only translated from this one, and websites refuse to give many of them.
            true => code.ends_with("-orig"),
            false => *code != "live_chat" && code.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c)),
        });
        let entry = |(code, files): (&String, &Vec<Caption>)| {
            let name = files.iter().find_map(|file| file.name.clone()).filter(|name| !name.is_empty());
            Subtitles { name: name.unwrap_or_else(|| code.trim_end_matches("-orig").to_string()), code: code.clone(), is_automatic }
        };
        entries.map(entry).collect::<Vec<_>>()
    };
    let mut result = read(&info.subtitles, false);
    result.extend(read(&info.automatic_captions, true));
    result
}

/// The videos of a playlist.
#[derive(Debug, Clone, PartialEq)]
pub struct Playlist {
    pub title: String,
    pub videos: Vec<Listed>,
    pub signs_in: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Listed {
    #[serde(skip)]
    pub address: String,
    pub title: String,
    pub seconds: u64,
}

fn read_playlist(text: &[u8]) -> Result<Playlist, String> {
    const EMPTY: &str = "This playlist is empty, or not everyone may see it";
    let info: Info = serde_json::from_slice(text).map_err(|_| EMPTY.to_string())?;
    let videos: Vec<Listed> = info
        .entries
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|video| {
            let title = video.title.filter(|title| !matches!(title.as_str(), "" | "[Private video]" | "[Deleted video]"))?;
            let address = video.url.filter(|address| Url::parse(address).is_ok_and(|url| matches!(url.scheme(), "http" | "https")))?;
            Some(Listed { address, title: title.chars().take(200).collect(), seconds: video.duration.unwrap_or(0.0) as u64 })
        })
        .take(MAX_PLAYLIST)
        .collect();
    if videos.is_empty() {
        return Err(EMPTY.into());
    }
    let title = info.title.filter(|title| !title.is_empty()).unwrap_or_else(|| "Playlist".into());
    Ok(Playlist { title, videos, signs_in: false })
}

/// The address of the playlist that a page of YouTube belongs to. Mixes have no end and differ
/// for everyone, so they are none.
pub fn playlist_of(page: &str) -> Option<String> {
    let url = Url::parse(page).ok().filter(|_| is_youtube(page))?;
    let list = url.query_pairs().find(|(name, _)| name == "list")?.1.into_owned();
    let is_fine = list.len() >= 2 && !list.starts_with("RD") && list.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c));
    is_fine.then(|| format!("https://www.youtube.com/playlist?list={list}"))
}

/// Whether a page shows a playlist and no video.
pub fn is_only_playlist(page: &str) -> bool {
    playlist_of(page).is_some() && Url::parse(page).is_ok_and(|url| url.path() == "/playlist")
}

/// Whether this is the page of one video of YouTube.
pub fn is_video_page(address: &str) -> bool {
    let Ok(url) = Url::parse(address) else { return false };
    let host = url.host_str().unwrap_or_default();
    is_youtube(address)
        && (host == "youtu.be" && url.path().len() > 5
            || url.path() == "/watch" && url.query_pairs().any(|(name, _)| name == "v")
            || url.path().starts_with("/shorts/"))
}

/// Qualities that fit any video, for a whole playlist.
pub fn usual_choices() -> Vec<Choice> {
    let mut choices = vec![Choice { label: "Best quality".into(), format: "bv*+ba[ext=m4a]/bv*+ba/b/bv*".into(), ..Choice::default() }];
    for height in [1080, 720, 480, 360] {
        let most = format!("bv*[height<={height}]");
        choices.push(Choice {
            label: format!("Up to {height}p"),
            format: format!("{most}[vcodec^=avc]+ba[ext=m4a]/{most}+ba[ext=m4a]/{most}+ba/b[height<={height}]/bv*+ba/b/bv*"),
            ..Choice::default()
        });
    }
    for (label, sound) in [("Sound only, M4A", "m4a"), ("Sound only, MP3", "mp3")] {
        choices.push(Choice { label: label.into(), format: "ba[ext=m4a]/ba/b".into(), sound: sound.into(), size: 0 });
    }
    choices
}

/// What to save of each video of a playlist.
pub fn plan_for_list(choice: Choice, signs_in: bool, subtitles: bool) -> Plan {
    Plan { choice, signs_in, subtitles: if subtitles { USUAL_SUBTITLES.into() } else { String::new() }, ..Plan::default() }
}

/// Finds out which videos a playlist has.
pub fn look_up_playlist(tools: &Tools, address: &str, login: &Login, private: bool, stopper: &Stopper) -> Result<Playlist, String> {
    let look = |signs_in: bool| {
        let visit = Visit { address, page: "", login: signs_in.then_some(login), private, answer: None };
        let mut answer = Vec::new();
        let args = ["-J", "--flat-playlist", "--playlist-items", &format!("1:{MAX_PLAYLIST}")].map(String::from);
        let result = run(tools, &visit, &args, stopper, |line| {
            if line.starts_with('{') {
                answer = line.as_bytes().to_vec();
            }
        });
        result.map_err(|error| explain(&error).0)?;
        read_playlist(&answer)
    };
    match look(false) {
        Err(_) if !login.cookies.is_empty() && !stopper.is_stopped() => look(true).map(|found| Playlist { signs_in: true, ..found }),
        found => found,
    }
}

const PROTECTED: &str = "The website protects this video against copying (DRM), so it cannot be downloaded";

/// Turns the last error of yt-dlp into words for the person. Also tells whether signing in can
/// help, and whether it can work a moment later.
fn explain(error: &str) -> (String, bool, bool) {
    let text = error.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| text.contains(word));
    let answer = |text: &str, signs_in, may_pass| (text.to_string(), signs_in, may_pass);
    if has(&["drm"]) {
        return answer(PROTECTED, false, false);
    }
    if has(&["not a bot", "sign in", "log in", "login", "logged-in", "--cookies", "registered users", "private video", "members", "subscri", "premium"]) {
        return answer("The website shows this video only to people who sign in, or who pay for it. Sign in there with Zivar, then try again", true, false);
    }
    if has(&["not available in your", "geo", "your country"]) {
        return answer("The website does not offer this video in your country", false, false);
    }
    if has(&["unsupported url", "no video", "unable to extract", "no media"]) {
        return answer("No video was found on this page", true, false);
    }
    if has(&["no space left", "not enough space"]) {
        return answer("There is not enough room on the disk", false, false);
    }
    if has(&["error 403", "error 401"]) {
        return answer("The website does not allow this download. Open the page again and try once more", true, true);
    }
    if has(&["error 404", "error 410"]) {
        return answer("The video is no longer there. Open the page again and try once more", false, false);
    }
    if has(&["timed out", "getaddrinfo", "resolve", "connection", "unreachable", "incompleteread", "error 5", "error 429", "remote end closed", "ssl"]) {
        return answer("The connection to the website was lost", false, true);
    }
    // Without the name of the part of yt-dlp that failed, and without its requests for reports.
    let own = error.trim_start_matches("ERROR:").trim();
    let own = own.strip_prefix('[').and_then(|rest| rest.split_once(']')).map_or(own, |(_, rest)| rest.trim());
    let own = own.split("; please report").next().unwrap_or_default().split("(caused by").next().unwrap_or_default().trim();
    let own: String = own.chars().take(200).collect();
    (if own.is_empty() { "The video could not be downloaded".into() } else { own }, true, false)
}

// ---- Running yt-dlp ----

/// Ends a program together with everything that it started.
#[derive(Clone, Default)]
pub struct Stopper(Arc<Mutex<Stopping>>);

#[derive(Default)]
struct Stopping {
    is_stopped: bool,
    group: Option<Group>,
}

impl Stopper {
    pub fn stop(&self) {
        let mut stopping = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        stopping.is_stopped = true;
        if let Some(group) = stopping.group.take() {
            group.end();
        }
    }

    pub fn is_stopped(&self) -> bool {
        self.0.lock().is_ok_and(|stopping| stopping.is_stopped)
    }

    fn holds(&self, child: &Child) -> io::Result<()> {
        let group = Group::of(child)?;
        let mut stopping = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if stopping.is_stopped {
            group.end();
        } else {
            stopping.group = Some(group);
        }
        Ok(())
    }

    fn lets_go(&self) {
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).group = None;
    }
}

/// A program and those that it starts. On Windows they also end when Zivar does.
#[cfg(target_os = "windows")]
struct Group(windows::Win32::Foundation::HANDLE);

#[cfg(target_os = "windows")]
unsafe impl Send for Group {}

#[cfg(target_os = "windows")]
impl Group {
    fn of(child: &Child) -> io::Result<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
        };
        unsafe {
            let group = Self(CreateJobObjectW(None, None)?);
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let size = size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
            SetInformationJobObject(group.0, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size)?;
            AssignProcessToJobObject(group.0, HANDLE(child.as_raw_handle()))?;
            Ok(group)
        }
    }

    fn end(&self) {
        let _ = unsafe { windows::Win32::System::JobObjects::TerminateJobObject(self.0, 1) };
    }
}

#[cfg(target_os = "windows")]
impl Drop for Group {
    fn drop(&mut self) {
        let _ = unsafe { windows::Win32::Foundation::CloseHandle(self.0) };
    }
}

#[cfg(not(target_os = "windows"))]
struct Group(u32);

#[cfg(not(target_os = "windows"))]
impl Group {
    fn of(child: &Child) -> io::Result<Self> {
        Ok(Self(child.id()))
    }

    fn end(&self) {
        let _ = Command::new("kill").args(["-KILL", "--", &format!("-{}", self.0)]).status();
    }
}

/// How yt-dlp has to ask the website.
struct Visit<'a> {
    address: &'a str,
    page: &'a str,
    /// `None` asks as a stranger.
    login: Option<&'a Login>,
    /// Leaves nothing behind.
    private: bool,
    /// Takes what an earlier visit found out from this file instead of asking the website.
    answer: Option<&'a Path>,
}

/// Writes a line for the configuration of yt-dlp. It reads them like a shell.
fn option(name: &str, value: &str) -> String {
    let value: String = value.chars().filter(|c| !c.is_control()).collect();
    format!("{name} '{}'\n", value.replace('\'', r#"'"'"'"#))
}

/// Runs yt-dlp until it is done. `hear` gets each line that it writes. The error is its last one.
fn run(tools: &Tools, visit: &Visit, args: &[String], stopper: &Stopper, mut hear: impl FnMut(&str)) -> Result<(), String> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let name = format!("run-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
    // Programs that are stopped leave files behind, so these get a place that Zivar clears.
    let scratch = video_tools::dir().join(name);
    let _ = std::fs::create_dir_all(&scratch);
    let result = run_in(&scratch, tools, visit, args, stopper, &mut hear);
    let _ = std::fs::remove_dir_all(&scratch);
    result
}

fn run_in(scratch: &Path, tools: &Tools, visit: &Visit, args: &[String], stopper: &Stopper, hear: &mut dyn FnMut(&str)) -> Result<(), String> {
    // Only programs of the same person can see what goes through a pipe, unlike the arguments.
    let mut secrets = String::new();
    if let Some(login) = visit.login {
        if !login.cookies.is_empty() {
            secrets += &option("--add-headers", &format!("Cookie:{}", login.cookies));
        }
        if !login.user_agent.is_empty() {
            secrets += &option("--user-agent", &login.user_agent);
        }
    }
    if let Some(page) = rules::referrer_for(visit.page, visit.address).filter(|_| visit.page != visit.address) {
        secrets += &option("--add-headers", &format!("Referer:{page}"));
    }
    // The person can choose another way to the internet than that of the system.
    let _relay = if connection::follows_system() {
        None
    } else {
        let relay = relay::Relay::start().map_err(|err| format!("Zivar could not connect the additional tools ({err})"))?;
        secrets += &option("--proxy", &relay.address());
        Some(relay)
    };

    let mut command = Command::new(&tools.yt_dlp);
    command
        .args(["--ignore-config", "--config-locations", "-", "--no-plugin-dirs", "--no-warnings", "--no-colors", "--encoding", "utf-8"])
        .args(["--no-playlist", "--socket-timeout", "30", "--no-js-runtimes"]);
    if !tools.scripts.is_empty() {
        command.args(["--js-runtimes", &tools.scripts]);
    }
    if visit.private {
        command.arg("--no-cache-dir");
    } else {
        command.arg("--cache-dir").arg(video_tools::dir().join("cache"));
    }
    command
        .arg("--ffmpeg-location")
        .arg(&tools.ffmpeg)
        .args(args);
    match visit.answer {
        Some(file) => command.arg("--load-info-json").arg(file),
        None => command.args(["--", visit.address]),
    };
    command
        .envs([("TEMP", scratch), ("TMP", scratch), ("TMPDIR", scratch)])
        .env("PYTHONUTF8", "1")
        .current_dir(scratch)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(target_os = "windows")]
    std::os::windows::process::CommandExt::creation_flags(&mut command, NO_WINDOW);
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);

    let mut child = command.spawn().map_err(|err| format!("The additional tools could not be started ({err})"))?;
    if let Err(err) = stopper.holds(&child) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("The additional tools could not be started ({err})"));
    }
    if let Some(mut input) = child.stdin.take() {
        let _ = input.write_all(secrets.as_bytes());
    }
    let errors = child.stderr.take().map(|errors| {
        std::thread::spawn(move || {
            let mut last = String::new();
            read_lines(errors, |line| {
                if line.starts_with("ERROR:") {
                    last = line.to_string();
                }
            });
            last
        })
    });
    if let Some(output) = child.stdout.take() {
        read_lines(output, hear);
    }
    let status = child.wait();
    stopper.lets_go();
    let error = errors.and_then(|errors| errors.join().ok()).unwrap_or_default();
    match status {
        Ok(status) if status.success() => Ok(()),
        _ => Err(error),
    }
}

fn read_lines(source: impl io::Read, mut hear: impl FnMut(&str)) {
    let mut source = BufReader::new(source);
    let mut line = Vec::new();
    while source.read_until(b'\n', &mut line).is_ok_and(|count| count > 0) {
        hear(String::from_utf8_lossy(&line).trim_end());
        line.clear();
    }
}

/// Finds out how a video can be saved. `logins` belong to `asked.addresses()`, in that order.
pub fn look_up(tools: &Tools, asked: &Asked, logins: &[Login], private: bool, stopper: &Stopper) -> Result<Found, String> {
    let found = try_addresses(tools, asked, logins, private, stopper);
    // The website may have changed since this version of yt-dlp.
    if found.is_err() && !stopper.is_stopped() && video_tools::renew(true)
        && let Some(tools) = video_tools::find()
    {
        return try_addresses(&tools, asked, logins, private, stopper);
    }
    found
}

fn try_addresses(tools: &Tools, asked: &Asked, logins: &[Login], private: bool, stopper: &Stopper) -> Result<Found, String> {
    let addresses = asked.addresses();
    let stranger = Login::default();
    let login_for = |at: usize| logins.get(at).unwrap_or(&stranger);
    let page = asked.referrer();

    // Players load one list with all qualities, and then the list of the quality they play.
    let mut streams: Vec<(usize, bool)> = Vec::new();
    for at in 0..asked.streams.len() {
        if stopper.is_stopped() {
            break;
        }
        if let Some(text) = download_engine::read_start(&addresses[at], page, login_for(at)) {
            let is_list = text.contains("#EXT-X-STREAM-INF") || text.contains("<MPD");
            if is_list || text.contains("#EXTM3U") {
                streams.push((at, is_list));
            }
            if is_list {
                break;
            }
        }
    }
    // Stable, so the most likely one stays in front.
    streams.sort_by_key(|&(_, is_list)| !is_list);

    let mut failure = None;
    let look = |at: usize, signs_in: bool| {
        let visit = Visit { address: &addresses[at], page, login: signs_in.then(|| login_for(at)), private, answer: None };
        let mut answer = Vec::new();
        run(tools, &visit, &["-J", "--playlist-items", "1"].map(String::from), stopper, |line| {
            if line.starts_with('{') {
                answer = line.as_bytes().to_vec();
            }
        })?;
        let info = read_info(&answer)?;
        let title = match info.title.as_deref() {
            // The name of a stream says nothing.
            Some(title) if at + 1 == addresses.len() && !title.is_empty() => title.to_string(),
            _ => asked.title.clone(),
        };
        let choices = choices(&info)?;
        let answer = (!signs_in).then(|| Answer(answer.into()));
        Ok::<_, String>(Found { address: addresses[at].clone(), title: name_of(&title, "video"), choices, signs_in, answer, subtitles: subtitles(&info) })
    };
    for (at, _) in streams.into_iter().take(2) {
        match look(at, true) {
            Ok(found) => return Ok(found),
            Err(error) => _ = failure.get_or_insert(explain(&error).0),
        }
        if stopper.is_stopped() {
            return Err(String::new());
        }
    }
    let Some(last) = addresses.len().checked_sub(1).filter(|_| !asked.page.is_empty()) else {
        return Err(failure.unwrap_or_else(|| "No video was found on this page".into()));
    };
    // Most websites show their videos to everyone, and then nothing about the person is sent.
    let error = match look(last, false) {
        Ok(found) => return Ok(found),
        Err(error) => error,
    };
    let (text, may_sign_in, _) = explain(&error);
    if may_sign_in && !login_for(last).cookies.is_empty() && !stopper.is_stopped() {
        return look(last, true).map_err(|error| failure.unwrap_or(explain(&error).0));
    }
    Err(failure.unwrap_or(text))
}

/// How a download is getting on.
pub struct Progress {
    pub received: u64,
    pub total: u64,
    pub speed: u64,
}

pub struct Failed {
    pub text: String,
    /// Whether it can work a moment later.
    pub may_pass: bool,
}

/// How to get a video that was chosen.
pub struct Order<'a> {
    pub address: &'a str,
    pub page: &'a str,
    pub login: &'a Login,
    pub plan: &'a Plan,
    /// A folder for this download alone. What is in it already is not fetched again.
    pub dir: &'a Path,
    pub connections: u8,
    /// In bytes per second. Zero for no limit.
    pub speed_limit: u64,
    pub private: bool,
}

/// Downloads a video, and returns where the finished file is.
pub fn download(tools: &Tools, order: &Order, stopper: &Stopper, mut report: impl FnMut(Progress)) -> Result<PathBuf, Failed> {
    let choice = &order.plan.choice;
    let mut args: Vec<String> = [
        "--quiet", "--progress", "--newline", "--progress-delta", "0.5", "--no-simulate", "--no-mtime",
        "--progress-template", "download:ZV%(progress.{filename,downloaded_bytes,total_bytes,total_bytes_estimate,speed})j",
        "--print", "after_move:ZF%(filepath)j", "--merge-output-format", "mp4/mkv",
        "-o", "video.%(ext)s", "--playlist-items", "1", "-f", &choice.format,
    ]
    .map(String::from)
    .into();
    args.extend(["-P".to_string(), order.dir.to_string_lossy().into_owned()]);
    if order.speed_limit > 0 {
        // The limit counts for each connection.
        args.extend(["-N".into(), "1".into(), "--limit-rate".into(), order.speed_limit.to_string()]);
    } else {
        args.extend(["-N".into(), order.connections.to_string()]);
    }
    if !choice.sound.is_empty() {
        args.extend(["-x", "--audio-format", &choice.sound, "--audio-quality", "0"].map(String::from));
    }
    let mut with_subtitles = args.clone();
    let subtitles = &order.plan.subtitles;
    if !subtitles.is_empty() && choice.sound.is_empty() {
        let write = if order.plan.automatic_subtitles { "--write-auto-subs" } else { "--write-subs" };
        with_subtitles.extend([write, "--sub-langs", subtitles, "--embed-subs"].map(String::from));
    }
    let known = order.dir.join("video.json");
    let answer = order.plan.answer.as_ref().filter(|answer| std::fs::write(&known, &answer.0).is_ok());
    let login = order.plan.signs_in.then_some(order.login);
    let visit = Visit { address: order.address, page: order.page, login, private: order.private, answer: answer.map(|_| known.as_path()) };
    let mut file = None;
    let mut parts = Parts::default();
    let mut hear = |line: &str| {
        if let Some(text) = line.strip_prefix("ZV") {
            if let Ok(part) = serde_json::from_str::<Part>(text) {
                report(parts.add(part, choice.size));
            }
        } else if let Some(text) = line.strip_prefix("ZF") {
            file = serde_json::from_str::<PathBuf>(text).ok();
        }
    };
    let mut result = run(tools, &visit, &with_subtitles, stopper, &mut hear);
    // The video matters more than its subtitles, which websites refuse sooner.
    if result.as_ref().is_err_and(|error| error.contains("subtitle")) && !stopper.is_stopped() {
        result = run(tools, &visit, &args, stopper, &mut hear);
    }
    if let Err(error) = result {
        let (text, _, may_pass) = explain(&error);
        return Err(Failed { text, may_pass });
    }
    file.and_then(|file| Some(order.dir.join(file.file_name()?)))
        .filter(|file| file.is_file())
        .ok_or_else(|| Failed { text: "The video could not be downloaded".into(), may_pass: false })
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Part {
    filename: String,
    downloaded_bytes: Option<f64>,
    total_bytes: Option<f64>,
    total_bytes_estimate: Option<f64>,
    speed: Option<f64>,
}

/// Picture and sound often come as two files, one after the other.
#[derive(Default)]
struct Parts {
    names: HashSet<String>,
    earlier: u64,
    current: u64,
}

impl Parts {
    fn add(&mut self, part: Part, expected: u64) -> Progress {
        if self.names.insert(part.filename) {
            self.earlier += std::mem::take(&mut self.current);
        }
        self.current = part.downloaded_bytes.unwrap_or(0.0) as u64;
        let received = self.earlier + self.current;
        let known = self.earlier + part.total_bytes.or(part.total_bytes_estimate).unwrap_or(0.0) as u64;
        Progress { received, total: expected.max(known).max(received), speed: part.speed.unwrap_or(0.0) as u64 }
    }
}

#[cfg(test)]
#[path = "video_tests.rs"]
mod tests;
