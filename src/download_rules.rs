//! What Zivar does with a download before it starts: which ones its own engine takes over, what
//! the file may be called, and which kind of file it is.

use std::sync::RwLock;

use serde::{Deserialize, Serialize};
use url::Url;

/// Most connections that one file may use.
const MAX_CONNECTIONS: u8 = 16;
/// Most files that may download at the same time.
const MAX_AT_ONCE: u8 = 10;

/// File types that the engine takes over until the person changes the list. `*` stands for the
/// rest, so `R0*` covers the parts of a split archive.
const DEFAULT_TYPES: &str = "3GP 7Z AAC ACE AIF APK ARJ ASF AVI BIN BZ2 DEB DMG EXE FLAC GZ GZIP IMG ISO \
    LZH M4A M4V MKV MOV MP3 MP4 MPA MPE MPEG MPG MSI MSIX MSU OGG OGV PDF PKG PLJ PPS PPT QT R0* R1* \
    RA RAR RM RMVB RPM SEA SIT SITX TAR TIF TIFF WAV WEBM WMA WMV XZ Z ZIP ZST";

/// Websites that hand out files in their own way, taken over from Zivar DM.
const DEFAULT_SKIPPED_SITES: &str =
    "update.microsoft.com windowsupdate.com siteseal.thawte.com ecom.cimetz.com voice2page.com";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DownloadSettings {
    /// Connections for one file.
    pub connections: u8,
    /// Files that download at the same time. The others wait in the queue.
    pub at_once: u8,
    /// For all downloads together, in KB per second. Zero for no limit.
    pub speed_limit: u32,
    /// Saves videos, music, documents and so on in folders of their own.
    pub kind_folders: bool,
    /// Whether the engine takes over downloads that start on a website.
    pub capture: bool,
    /// Whether it shows the file and waits for an answer before it starts.
    pub ask: bool,
    pub types: Vec<String>,
    /// Websites whose downloads the engine leaves alone.
    pub skipped_sites: Vec<String>,
    /// Tells when a download is over while Zivar is in the background.
    pub notify: bool,
    /// Shows a download button on the videos of a page.
    pub video_button: bool,
    /// When downloads may run.
    pub schedule: Schedule,
    /// Offers to download links to files of the chosen types that the person copies.
    pub clipboard: bool,
    /// Downloads go on without the window, until all of them are over.
    pub keep_going: bool,
    /// Uses several connections to the internet for one file.
    pub all_networks: bool,
    /// The names of the networks to use. Empty for all of them.
    pub networks: Vec<String>,
}

/// The time of the day in which downloads may run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Schedule {
    pub on: bool,
    /// As `22:00`. The end can be on the next day.
    pub from: String,
    pub to: String,
    /// The days on which it starts, 0 for Sunday.
    pub days: Vec<u8>,
}

impl Default for Schedule {
    fn default() -> Self {
        Self { on: false, from: "22:00".into(), to: "06:00".into(), days: (0..7).collect() }
    }
}

const DAY: u16 = 24 * 60;

/// The minutes since midnight of a time such as `22:00`.
fn minutes_of(time: &str) -> Option<u16> {
    let (hours, minutes) = time.split_once(':')?;
    let (hours, minutes) = (hours.parse::<u16>().ok()?, minutes.parse::<u16>().ok()?);
    (hours < 24 && minutes < 60).then_some(hours * 60 + minutes)
}

impl Schedule {
    fn tidy(mut self) -> Self {
        let standard = Self::default();
        if minutes_of(&self.from).is_none() || minutes_of(&self.to).is_none() {
            (self.from, self.to) = (standard.from, standard.to);
        }
        self.days.retain(|&day| day < 7);
        self.days.sort_unstable();
        self.days.dedup();
        if self.days.is_empty() {
            self.days = standard.days;
        }
        self
    }

    /// Whether downloads may run on this day of the week, at this many minutes since midnight.
    pub fn is_open(&self, (day, minutes): (u8, u16)) -> bool {
        let (Some(from), Some(to)) = (minutes_of(&self.from), minutes_of(&self.to)) else { return true };
        if !self.on {
            return true;
        }
        // An end that is not after the start is on the next day.
        let length = if to > from { to - from } else { to + DAY - from };
        let started_today = minutes >= from && minutes - from < length;
        let started_yesterday = minutes + DAY - from < length;
        started_today && self.days.contains(&day) || started_yesterday && self.days.contains(&((day + 6) % 7))
    }
}

impl Default for DownloadSettings {
    fn default() -> Self {
        Self {
            connections: 4,
            at_once: 3,
            speed_limit: 0,
            kind_folders: false,
            capture: true,
            ask: true,
            types: DEFAULT_TYPES.split_whitespace().map(str::to_string).collect(),
            skipped_sites: DEFAULT_SKIPPED_SITES.split(' ').map(str::to_string).collect(),
            notify: true,
            video_button: true,
            schedule: Schedule::default(),
            clipboard: false,
            keep_going: true,
            all_networks: false,
            networks: Vec::new(),
        }
    }
}

impl DownloadSettings {
    /// Brings what a person filled in back to what Zivar can use.
    pub fn tidy(mut self) -> Self {
        self.connections = self.connections.clamp(1, MAX_CONNECTIONS);
        self.at_once = self.at_once.clamp(1, MAX_AT_ONCE);
        self.types = tidy_list(&self.types, |entry| {
            let entry = entry.trim_start_matches(['.', '*']).to_ascii_uppercase();
            let name = entry.strip_suffix('*').unwrap_or(&entry);
            let is_fine = (1..=12).contains(&name.len()) && name.chars().all(|c| c.is_ascii_alphanumeric());
            is_fine.then_some(entry)
        });
        self.skipped_sites = tidy_list(&self.skipped_sites, |entry| {
            let entry = entry.trim_start_matches("https://").trim_start_matches("http://");
            let host = entry.split('/').next()?.trim_start_matches("*.").trim_matches('.').to_ascii_lowercase();
            let is_fine = !host.is_empty() && host.chars().all(|c| c.is_ascii_alphanumeric() || "-._".contains(c));
            is_fine.then_some(host)
        });
        self.schedule = self.schedule.tidy();
        self.networks.truncate(32);
        self
    }

    /// Whether the engine should try to take over a download from a website.
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub fn wants(&self, url: &str, filename: &str) -> bool {
        let Ok(url) = Url::parse(url) else { return false };
        let Some(host) = url.host_str().filter(|_| matches!(url.scheme(), "http" | "https")) else {
            return false;
        };
        let host = host.to_ascii_lowercase();
        let is_skipped = |site: &String| host == *site || host.strip_suffix(site.as_str()).is_some_and(|rest| rest.ends_with('.'));
        self.capture && !self.skipped_sites.iter().any(is_skipped) && self.has_type(filename)
    }

    pub fn has_type(&self, filename: &str) -> bool {
        let extension = extension(filename).to_ascii_uppercase();
        !extension.is_empty()
            && self.types.iter().any(|entry| match entry.strip_suffix('*') {
                Some(start) => extension.starts_with(start),
                None => extension == *entry,
            })
    }
}

fn tidy_list(list: &[String], tidy: impl Fn(&str) -> Option<String>) -> Vec<String> {
    let mut result = Vec::new();
    for entry in list.iter().flat_map(|text| text.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';'))) {
        if let Some(entry) = tidy(entry).filter(|entry| !result.contains(entry)) {
            result.push(entry);
        }
    }
    result.truncate(300);
    result
}

/// The settings in use, for the places that WebView2 calls without passing anything along.
static IN_USE: RwLock<Option<DownloadSettings>> = RwLock::new(None);

pub fn use_settings(settings: &DownloadSettings) {
    if let Ok(mut in_use) = IN_USE.write() {
        *in_use = Some(settings.clone());
    }
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn in_use() -> DownloadSettings {
    IN_USE.read().ok().and_then(|settings| settings.clone()).unwrap_or_default()
}

pub fn extension(filename: &str) -> &str {
    match filename.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => extension,
        _ => "",
    }
}

/// The kind of a file, by which the list can be filtered. Each has a folder of the same name.
pub fn kind_of(filename: &str) -> &'static str {
    match extension(filename).to_ascii_lowercase().as_str() {
        "mp4" | "m4v" | "mkv" | "webm" | "mov" | "avi" | "wmv" | "flv" | "mpeg" | "mpg" | "mpe" | "ts" | "3gp"
        | "ogv" | "rmvb" | "rm" | "asf" | "qt" => "video",
        "mp3" | "m4a" | "aac" | "flac" | "wav" | "ogg" | "opus" | "wma" | "aif" | "aiff" | "mpa" | "ra" => "audio",
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "svg" | "bmp" | "tif" | "tiff" | "ico" | "avif" | "heic" | "psd" => "image",
        "pdf" | "txt" | "rtf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "pps" | "csv" | "epub" | "odt"
        | "ods" | "odp" | "md" => "document",
        "zip" | "rar" | "7z" | "tar" | "gz" | "gzip" | "tgz" | "bz2" | "xz" | "zst" | "iso" | "img" | "arj" | "lzh"
        | "ace" | "sit" | "sitx" | "z" | "cab" => "archive",
        "exe" | "msi" | "msix" | "msu" | "appx" | "apk" | "dmg" | "pkg" | "deb" | "rpm" | "appimage" | "bat"
        | "cmd" | "ps1" | "jar" => "program",
        _ => "other",
    }
}

pub fn folder_of(kind: &str) -> &'static str {
    match kind {
        "video" => "Videos",
        "audio" => "Music",
        "image" => "Images",
        "document" => "Documents",
        "archive" => "Archives",
        "program" => "Programs",
        _ => "Other",
    }
}

/// Makes a name that every system accepts and that shows what the file is.
pub fn safe_name(name: &str) -> String {
    let is_hidden = |c: char| c.is_control() || matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let clean: String = name
        .chars()
        // Some of these turn the text around, so that a program can look like a picture.
        .filter(|&c| !is_hidden(c))
        .map(|c| if r#"<>:"/\|?*"#.contains(c) { '_' } else { c })
        .collect();
    let mut clean = clean.trim().trim_end_matches(['.', ' ']).to_string();
    if clean.is_empty() {
        clean = "download".to_string();
    }
    let first = clean.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let is_device = matches!(first.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || first.len() == 4 && (first.starts_with("COM") || first.starts_with("LPT")) && first.ends_with(|c: char| c.is_ascii_digit());
    if is_device {
        clean.insert(0, '_');
    }
    const LONGEST: usize = 180;
    if clean.len() > LONGEST {
        let end = extension(&clean).to_string();
        let end = if end.is_empty() || end.len() > 16 { String::new() } else { format!(".{end}") };
        let mut cut = LONGEST - end.len();
        while !clean.is_char_boundary(cut) {
            cut -= 1;
        }
        clean = format!("{}{end}", clean[..cut].trim_end());
    }
    clean
}

/// The name of a file by its address, for as long as the server has not told it.
pub fn name_from_url(url: &str) -> String {
    let last = Url::parse(url)
        .ok()
        .and_then(|url| Some(url.path_segments()?.rfind(|part| !part.is_empty())?.to_string()))
        .unwrap_or_default();
    safe_name(&percent_decode(&last))
}

/// Reads the name of the file from a Content-Disposition header.
pub fn name_from_header(header: &str) -> Option<String> {
    let mut plain = None;
    for part in split_outside_quotes(header).into_iter().skip(1) {
        let Some((key, value)) = part.split_once('=') else { continue };
        let value = value.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            // This one says how it is encoded, so it goes before the other.
            "filename*" => {
                if let Some((_, text)) = value.trim_matches('"').split_once("''") {
                    return Some(safe_name(&percent_decode(text)));
                }
            }
            "filename" => {
                let text = match value.strip_prefix('"').and_then(|rest| rest.strip_suffix('"')) {
                    Some(quoted) => quoted.replace("\\\"", "\"").replace("\\\\", "\\"),
                    None => value.to_string(),
                };
                // Many servers encode this one as well, although it is not meant to be.
                plain = Some(if text.contains('%') { percent_decode(&text) } else { text });
            }
            _ => {}
        }
    }
    plain.filter(|name| !name.trim().is_empty()).map(|name| {
        // Only the last part counts when a server sends a whole path.
        safe_name(name.rsplit(['/', '\\']).next().unwrap_or_default())
    })
}

fn split_outside_quotes(header: &str) -> Vec<&str> {
    let (mut parts, mut start, mut quoted, mut escaped) = (Vec::new(), 0, false, false);
    for (at, c) in header.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            ';' if !quoted => {
                parts.push(&header[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    parts.push(&header[start..]);
    parts
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut result = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let code = (bytes[at] == b'%')
            .then(|| bytes.get(at + 1..at + 3))
            .flatten()
            .filter(|hex| hex.iter().all(u8::is_ascii_hexdigit))
            .and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok());
        result.push(code.unwrap_or(bytes[at]));
        at += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&result).into_owned()
}

/// What a page tells the server about itself, the way browsers do it by default: everything to
/// its own website, only the name of the website to others, and nothing without encryption.
pub fn referrer_for(page: &str, url: &str) -> Option<String> {
    let (mut page, url) = (Url::parse(page).ok()?, Url::parse(url).ok()?);
    if !matches!(page.scheme(), "http" | "https") || page.scheme() == "https" && url.scheme() == "http" {
        return None;
    }
    if page.origin() != url.origin() {
        return Some(format!("{}/", page.origin().ascii_serialization()));
    }
    page.set_fragment(None);
    let _ = page.set_username("");
    let _ = page.set_password(None);
    Some(page.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_chosen_files_are_taken_over() {
        let settings = DownloadSettings {
            skipped_sites: vec!["*.Example.com, http://kantor.test/unduh".into()],
            types: vec!["zip .exe r0* tar.gz ???".into()],
            ..Default::default()
        }
        .tidy();
        assert_eq!(settings.types, ["ZIP", "EXE", "R0*"]);
        assert_eq!(settings.skipped_sites, ["example.com", "kantor.test"]);
        assert!(settings.wants("https://situs.test/a", "A.Zip"));
        assert!(settings.wants("https://situs.test/a", "film.r01"));
        assert!(settings.wants("https://notexample.com/a", "a.exe"));
        assert!(!settings.wants("https://situs.test/a", "foto.jpg"));
        assert!(!settings.wants("https://situs.test/a", "zip"));
        assert!(!settings.wants("https://cdn.example.com/a", "a.zip"));
        assert!(!settings.wants("blob:https://situs.test/1", "a.zip"));
        assert!(!DownloadSettings { capture: false, ..settings }.wants("https://situs.test/a", "a.zip"));
    }

    #[test]
    fn numbers_stay_within_reach() {
        let settings = DownloadSettings { connections: 0, at_once: 99, ..Default::default() }.tidy();
        assert_eq!((settings.connections, settings.at_once), (1, 10));
        assert_eq!(DownloadSettings::default().tidy(), DownloadSettings::default());
    }

    #[test]
    fn a_schedule_can_end_on_the_next_day() {
        let night = Schedule { on: true, days: vec![1], ..Schedule::default() };
        let open = |day, hours: u16| night.is_open((day, hours * 60));
        assert!(!open(1, 21) && open(1, 22) && open(1, 23) && open(2, 0) && open(2, 5));
        assert!(!open(2, 6) && !open(2, 22) && !open(1, 5));
        assert!(Schedule { on: false, ..night.clone() }.is_open((3, 720)));
        let day = Schedule { on: true, from: "08:30".into(), to: "17:00".into(), days: vec![6, 6, 9] }.tidy();
        assert_eq!(day.days, [6]);
        assert!(day.is_open((6, 510)) && !day.is_open((6, 509)) && !day.is_open((6, 1020)) && !day.is_open((0, 600)));
        let whole = Schedule { on: true, from: "00:00".into(), to: "00:00".into(), days: vec![] }.tidy();
        assert!((0..7).all(|day| whole.is_open((day, 0)) && whole.is_open((day, 1439))));
        assert_eq!(Schedule { from: "25:00".into(), ..Schedule::default() }.tidy(), Schedule::default());
    }

    #[test]
    fn names_are_safe_for_every_system() {
        assert_eq!(safe_name("a/b\\c:d.zip"), "a_b_c_d.zip");
        assert_eq!(safe_name("  laporan.pdf. . "), "laporan.pdf");
        assert_eq!(safe_name("con.txt"), "_con.txt");
        assert_eq!(safe_name("COM1"), "_COM1");
        assert_eq!(safe_name("command.txt"), "command.txt");
        assert_eq!(safe_name("foto\u{202e}gpj.exe"), "fotogpj.exe");
        assert_eq!(safe_name(".."), "download");
        let long = safe_name(&format!("{}.tar", "é".repeat(200)));
        assert!(long.len() <= 180 && long.ends_with("é.tar"), "{long}");
    }

    #[test]
    fn names_come_from_the_address_or_the_server() {
        assert_eq!(name_from_url("https://a.test/unduh/Buku%20Saya.pdf?x=1#y"), "Buku Saya.pdf");
        assert_eq!(name_from_url("https://a.test/"), "download");
        assert_eq!(name_from_url("https://a.test/100%.zip"), "100%.zip");
        let name = |header| name_from_header(header).unwrap();
        assert_eq!(name("attachment; filename=\"a; b.zip\""), "a; b.zip");
        assert_eq!(name("attachment; filename=x.zip; filename*=UTF-8''r%C3%A9sum%C3%A9.pdf"), "résumé.pdf");
        assert_eq!(name("attachment;filename=polos.exe"), "polos.exe");
        assert_eq!(name("attachment; filename=\"..\\..\\windows\\a.dll\""), "a.dll");
        assert_eq!(name_from_header("attachment"), None);
        assert_eq!(name_from_header("inline; filename=\"\""), None);
    }

    #[test]
    fn other_websites_learn_only_where_a_link_was() {
        let page = "https://a.test/rahasia?token=1#x";
        assert_eq!(referrer_for(page, "https://a.test/f.zip").unwrap(), "https://a.test/rahasia?token=1");
        assert_eq!(referrer_for(page, "https://b.test/f.zip").unwrap(), "https://a.test/");
        assert_eq!(referrer_for(page, "http://a.test/f.zip"), None);
        assert_eq!(referrer_for("zivar://downloads", "https://a.test/f.zip"), None);
    }

    #[test]
    fn files_have_a_kind() {
        for (name, kind) in [("a.MP4", "video"), ("b.tar.gz", "archive"), ("c.exe", "program"), ("d", "other"), (".pdf", "other")] {
            assert_eq!(kind_of(name), kind, "{name}");
        }
    }
}
