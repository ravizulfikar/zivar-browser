//! Zivar's own download engine. It gets a file over several connections at once, goes on where it
//! stopped, also after a restart, and keeps to a queue and a speed limit.
//!
//! The parts of a file go straight to their place in one file beside the final one, so a download
//! never needs more room than the file itself. Threads exist only while something downloads.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::Digest;
use ureq::http::{Response, StatusCode, header};
use url::Url;

use crate::api_connect::{self, Stop};
use crate::download_rules::{self as rules, DownloadSettings};
use crate::downloads;
use crate::networks::{self, Network};
use crate::{sealed, video, video_tools};

/// A part is only divided when both halves are worth a connection of their own.
const SMALLEST_PART: u64 = 1024 * 1024;
const BUFFER: usize = 128 * 1024;
const REPORT_INTERVAL: Duration = Duration::from_millis(500);
/// How often the progress is written down, for when Zivar or the computer goes down.
const SAVE_INTERVAL: Duration = Duration::from_secs(5);
/// How long a server may stay silent.
const SILENCE: Duration = Duration::from_secs(45);
/// The same while WebView2 waits for the engine to decide about a download.
const SHORT_SILENCE: Duration = Duration::from_secs(8);
/// Smaller files are there before a second network is of use.
const SMALLEST_FOR_NETWORKS: u64 = 4 * 1024 * 1024;
const MAX_REDIRECTS: usize = 10;
/// How often a connection may fail in a row without getting anything.
const MAX_FAILURES: u32 = 8;
/// How long a download waits for a new link that the person clicks on a page.
const AWAIT_LINK: Duration = Duration::from_secs(180);
const UNKNOWN_END: u64 = u64::MAX;
/// For systems where the name of the browser is not known. Many servers want to see one.
pub const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15";

#[derive(Debug, Clone)]
pub enum Event {
    Changed(Box<Report>),
    /// Only the numbers changed. `total` is there when that changed as well.
    Progress { id: u32, received: u64, total: Option<u64>, speed: u64, connections: usize, networks: Arc<[String]> },
    /// The answer to `check_sum`: the name of the method and the value, or what went wrong.
    Sum { id: u32, result: Result<(&'static str, String), String> },
}

/// What the list shows about a download.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub id: u32,
    /// One of the states in `downloads`.
    pub state: &'static str,
    pub filename: String,
    pub path: String,
    pub url: String,
    pub received: u64,
    pub total: Option<u64>,
    /// Whether it can go on after a pause.
    pub resumable: bool,
    pub needs_confirm: bool,
    pub awaits_link: bool,
    pub error: String,
}

/// What the website needs to see to recognize the person. It is never written down.
#[derive(Clone, Default)]
pub struct Login {
    pub cookies: String,
    pub user_agent: String,
}

impl std::fmt::Debug for Login {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Login")
    }
}

/// A file as its server describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    /// The address after all redirects, and the cookies for it.
    address: String,
    cookies: String,
    pub total: Option<u64>,
    /// Whether the server can send any part of the file, and tells when the file changed.
    pub resumable: bool,
    etag: String,
    modified: String,
    name: Option<String>,
    pub mime: String,
}

impl Found {
    /// The name that the server gives the file, or else the one in its address.
    pub fn file_name(&self) -> String {
        let name = || {
            let name = rules::name_from_url(&self.address);
            match extension_for(&self.mime).filter(|_| rules::extension(&name).is_empty()) {
                Some(extension) => format!("{name}.{extension}"),
                None => name,
            }
        };
        self.name.clone().unwrap_or_else(name)
    }
}

pub struct New {
    pub url: String,
    /// The page with the link.
    pub page: String,
    /// `None` leaves the name to the server.
    pub name: Option<String>,
    pub dir: PathBuf,
    /// Leaves no trace on this computer other than the file.
    pub private: bool,
    pub total: Option<u64>,
    pub resumable: bool,
    /// For videos that yt-dlp gets. `url` is then where it finds the video.
    pub video: Option<video::Plan>,
    /// A folder inside `dir` for files that belong together, or empty.
    pub folder: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Begin {
    Now,
    /// Shows the file and waits for `start` or `cancel`.
    Ask,
    Later,
}

/// Everything it takes to go on with a download after a restart.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Plan {
    url: String,
    page: String,
    name: String,
    /// The name is final. Otherwise the server may still change it.
    named: bool,
    dir: PathBuf,
    /// Where the finished file goes. Empty until the name is final.
    path: PathBuf,
    total: Option<u64>,
    resumable: bool,
    etag: String,
    modified: String,
    parts: Vec<Part>,
    /// The person already chose to keep this file, although it can harm the computer.
    kept: bool,
    /// The address was replaced, so the server may describe the same file in another way.
    moved: bool,
    video: Option<video::Plan>,
    folder: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Part {
    next: u64,
    end: u64,
    #[serde(skip)]
    is_busy: bool,
}

impl Part {
    fn left(&self) -> u64 {
        self.end - self.next
    }
}

impl Plan {
    fn part_path(&self) -> PathBuf {
        downloads::part_path(&self.path)
    }

    fn received(&self) -> u64 {
        match &self.video {
            Some(video) => video.received,
            None => received(&self.parts, self.total),
        }
    }

    fn is_complete(&self) -> bool {
        !self.parts.is_empty() && self.parts.iter().all(|part| part.left() == 0)
    }

    /// Takes over what the server says about the file now. Parts from an earlier attempt only
    /// stay when it is still the same file.
    fn update(&mut self, found: &Found, connections: usize) -> Result<(), String> {
        if self.total.is_some() && self.total != found.total && found.mime == "text/html" {
            return Err("The website sent a page instead of the file. Sign in there again, then try again".into());
        }
        let is_same = self.resumable
            && found.resumable
            && self.total == found.total
            && (self.moved || self.etag == found.etag && self.modified == found.modified)
            && self.part_path().metadata().is_ok_and(|file| Some(file.len()) == self.total);
        if self.moved && self.received() > 0 && !is_same {
            return Err("The new link leads to another file, so the download cannot go on with it".into());
        }
        self.moved = false;
        self.total = found.total;
        self.resumable = found.resumable;
        self.etag.clone_from(&found.etag);
        self.modified.clone_from(&found.modified);
        if !is_same || self.parts.is_empty() {
            self.parts = divide(found.total, if found.resumable { connections } else { 1 });
        }
        Ok(())
    }

    fn choose_path(&mut self, found: &Found, kind_folders: bool) {
        if !self.path.as_os_str().is_empty() {
            return;
        }
        if !self.named {
            self.name = found.file_name();
            self.named = true;
        }
        self.set_path(downloads::claim(&self.dir_for(kind_folders), &self.name));
    }

    /// Where the file may be saved, by the settings.
    fn dir_for(&self, kind_folders: bool) -> PathBuf {
        let dir = if kind_folders { self.dir.join(rules::folder_of(rules::kind_of(&self.name))) } else { self.dir.clone() };
        if self.folder.is_empty() { dir } else { dir.join(&self.folder) }
    }

    fn set_path(&mut self, path: PathBuf) {
        self.name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        self.path = path;
    }
}

fn received(parts: &[Part], total: Option<u64>) -> u64 {
    match total {
        _ if parts.is_empty() => 0,
        Some(total) => total.saturating_sub(parts.iter().map(Part::left).sum()),
        None => parts[0].next,
    }
}

fn divide(total: Option<u64>, connections: usize) -> Vec<Part> {
    let Some(total) = total else { return vec![Part { next: 0, end: UNKNOWN_END, is_busy: false }] };
    let count = (total / SMALLEST_PART).clamp(1, connections.max(1) as u64);
    (0..count).map(|i| Part { next: total * i / count, end: total * (i + 1) / count, is_busy: false }).collect()
}

fn extension_for(mime: &str) -> Option<&'static str> {
    Some(match mime {
        "application/pdf" => "pdf",
        "application/zip" | "application/x-zip-compressed" => "zip",
        "application/x-7z-compressed" => "7z",
        "application/vnd.rar" | "application/x-rar-compressed" => "rar",
        "application/gzip" => "gz",
        "application/x-msdownload" | "application/vnd.microsoft.portable-executable" => "exe",
        "application/x-msi" => "msi",
        "application/vnd.android.package-archive" => "apk",
        "application/json" => "json",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => "docx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => "xlsx",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation" => "pptx",
        "video/mp4" => "mp4",
        "video/webm" => "webm",
        "video/x-matroska" => "mkv",
        "audio/mpeg" => "mp3",
        "audio/mp4" => "m4a",
        "audio/wav" => "wav",
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/svg+xml" => "svg",
        "text/plain" => "txt",
        "text/csv" => "csv",
        "text/html" => "html",
        _ => return None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Status {
    Asking,
    Queued,
    Running,
    Paused,
    /// Waits for the person to keep or discard a file that can harm the computer.
    Unsure,
    Failed,
}

struct Job {
    plan: Plan,
    login: Login,
    status: Status,
    error: String,
    private: bool,
    run: Option<Arc<Run>>,
    /// Throws the download away once its threads have stopped.
    dropped: bool,
    /// Goes on by itself once its threads have stopped.
    again: bool,
    awaits_link: Option<Instant>,
    /// Does not wait for the schedule.
    ignores_schedule: bool,
}

impl Job {
    fn report(&self, id: u32) -> Event {
        let state = match self.status {
            Status::Asking => downloads::ASKING,
            Status::Queued => downloads::QUEUED,
            Status::Running | Status::Unsure => downloads::ACTIVE,
            Status::Paused => downloads::PAUSED,
            Status::Failed => downloads::FAILED,
        };
        self.report_as(id, state)
    }

    fn report_as(&self, id: u32, state: &'static str) -> Event {
        let plan = &self.plan;
        Event::Changed(Box::new(Report {
            id,
            state,
            filename: plan.name.clone(),
            path: plan.path.to_string_lossy().into_owned(),
            url: plan.url.clone(),
            received: plan.received(),
            total: plan.total,
            resumable: plan.resumable,
            needs_confirm: self.status == Status::Unsure,
            awaits_link: self.awaits_link.is_some(),
            error: self.error.clone(),
        }))
    }
}

#[derive(Default)]
struct State {
    jobs: HashMap<u32, Job>,
    /// Who is next, starting with the first.
    queue: Vec<u32>,
    /// The schedule keeps downloads from running at the moment.
    is_closed: bool,
}

struct Shared {
    state: Mutex<State>,
    /// Rings when the threads of a download have stopped.
    stopped: Condvar,
    limiter: Limiter,
    settings: Mutex<DownloadSettings>,
    /// Holds the plans of downloads that are not over.
    dir: PathBuf,
    /// Held while Zivar is open. A second Zivar goes without it and leaves the plans alone.
    lock: Option<File>,
    report: Box<dyn Fn(Event) + Send + Sync>,
    networks: Mutex<ChooseNetworks>,
}

/// Finds the networks for a download from this host.
type ChooseNetworks = fn(&DownloadSettings, &str) -> Vec<Network>;

pub struct Engine(Arc<Shared>);

impl Engine {
    pub fn new(dir: PathBuf, settings: &DownloadSettings, report: impl Fn(Event) + Send + Sync + 'static) -> Self {
        let _ = std::fs::create_dir_all(&dir);
        let lock = File::create(dir.join("lock")).ok().filter(|file| file.try_lock().is_ok());
        let shared = Shared {
            state: Mutex::default(),
            stopped: Condvar::new(),
            limiter: Limiter::default(),
            settings: Mutex::default(),
            dir,
            lock,
            report: Box::new(report),
            networks: Mutex::new(networks::chosen),
        };
        let engine = Self(Arc::new(shared));
        engine.use_settings(settings);
        engine
    }

    /// A new number of connections counts for downloads that start from now on.
    pub fn use_settings(&self, settings: &DownloadSettings) {
        self.0.limiter.set(u64::from(settings.speed_limit) * 1024);
        *open(&self.0.settings) = settings.clone();
        self.0.fill_places(&mut self.0.lock());
    }

    /// Brings back the downloads that were not over when Zivar closed, all paused. Plans of
    /// downloads that the list no longer has are thrown away.
    pub fn restore(&self, is_listed: impl Fn(u32) -> bool) {
        if self.0.lock.is_none() {
            return;
        }
        let Ok(files) = std::fs::read_dir(&self.0.dir) else { return };
        let mut state = self.0.lock();
        for file in files.flatten().map(|file| file.path()) {
            let id = file.file_stem().and_then(|stem| stem.to_str()?.parse::<u32>().ok());
            let is_plan = |extension: &std::ffi::OsStr| extension == "json" || extension == sealed::EXTENSION;
            let Some(id) = id.filter(|id| file.extension().is_some_and(is_plan) && !state.jobs.contains_key(id)) else {
                continue;
            };
            // A plan of an earlier version is encrypted by reading it.
            let file = self.0.plan_file(id);
            let plan = sealed::read(&file).and_then(|text| serde_json::from_slice::<Plan>(&text).ok());
            let Some(plan) = plan.filter(|plan| plan.parts.iter().all(|part| part.next <= part.end)) else {
                sealed::remove(&file);
                continue;
            };
            let job = Job::new(plan, Login::default(), Status::Paused, false);
            if !is_listed(id) {
                self.0.throw_away(id, &job.plan);
                continue;
            }
            if !job.plan.path.as_os_str().is_empty() {
                downloads::claim_again(&job.plan.path);
            }
            (self.0.report)(job.report(id));
            state.jobs.insert(id, job);
        }
    }

    pub fn has(&self, id: u32) -> bool {
        self.0.lock().jobs.contains_key(&id)
    }

    /// The download of this address that is not over yet.
    pub fn with_address(&self, url: &str) -> Option<u32> {
        self.0.lock().jobs.iter().find(|(_, job)| job.plan.url == url && !job.dropped).map(|(&id, _)| id)
    }

    pub fn add(&self, id: u32, new: New, login: Login, begin: Begin) {
        let name = match &new.name {
            Some(name) => rules::safe_name(name),
            None => rules::name_from_url(&new.url),
        };
        let plan = Plan {
            named: new.name.is_some(),
            url: new.url,
            page: new.page,
            name,
            dir: new.dir,
            total: new.total,
            resumable: new.resumable,
            kept: new.video.is_some(),
            video: new.video,
            folder: if new.folder.is_empty() { String::new() } else { rules::safe_name(&new.folder) },
            ..Plan::default()
        };
        let status = match begin {
            Begin::Now => Status::Queued,
            Begin::Ask => Status::Asking,
            Begin::Later => Status::Paused,
        };
        let job = Job::new(plan, login, status, new.private);
        let mut state = self.0.lock();
        (self.0.report)(job.report(id));
        if status != Status::Asking {
            self.0.save(id, &job);
        }
        state.jobs.insert(id, job);
        if status == Status::Queued {
            state.queue.push(id);
            self.0.fill_places(&mut state);
        }
    }

    /// Answers a download that began with `Begin::Ask`. The person saw what kind of file it is,
    /// so there is no second question at the end.
    pub fn start(&self, id: u32, name: &str, now: bool) {
        let mut state = self.0.lock();
        let Some(job) = state.jobs.get_mut(&id).filter(|job| job.status == Status::Asking) else { return };
        if !name.trim().is_empty() {
            job.plan.name = rules::safe_name(name);
        }
        job.plan.kept = true;
        job.status = if now { Status::Queued } else { Status::Paused };
        self.0.save(id, job);
        (self.0.report)(job.report(id));
        if now {
            state.queue.push(id);
            self.0.fill_places(&mut state);
        }
    }

    /// Goes on with a download that is paused or failed.
    pub fn resume(&self, id: u32, login: Login) {
        self.resume_from(id, None, login);
    }

    /// Goes on with the same file from another address, for links that stopped working.
    pub fn change_address(&self, id: u32, url: &str, login: Login) {
        self.resume_from(id, Some(url), login);
    }

    fn resume_from(&self, id: u32, url: Option<&str>, login: Login) {
        let mut state = self.0.lock();
        let Some(job) = state.jobs.get_mut(&id).filter(|job| !job.dropped) else { return };
        if !matches!(job.status, Status::Paused | Status::Failed) {
            // A pause that has not come through yet.
            job.again |= job.run.as_ref().is_some_and(|run| run.is_halted()) && url.is_none();
            return;
        }
        if let Some(url) = url {
            job.plan.url = url.to_string();
            job.plan.moved = true;
        }
        job.login = login;
        job.awaits_link = None;
        job.error.clear();
        job.status = Status::Queued;
        self.0.save(id, job);
        (self.0.report)(job.report(id));
        state.queue.push(id);
        self.0.fill_places(&mut state);
    }

    pub fn pause(&self, id: u32) {
        let mut state = self.0.lock();
        state.queue.retain(|&queued| queued != id);
        let Some(job) = state.jobs.get_mut(&id) else { return };
        job.again = false;
        match job.status {
            Status::Queued => {
                job.status = Status::Paused;
                (self.0.report)(job.report(id));
            }
            Status::Running => job.halt(),
            _ => {}
        }
    }

    /// Gives a download up and removes what there is of it.
    pub fn cancel(&self, id: u32) {
        let mut state = self.0.lock();
        state.queue.retain(|&queued| queued != id);
        let Some(job) = state.jobs.get_mut(&id) else { return };
        if job.run.is_some() {
            job.dropped = true;
            job.halt();
        } else {
            self.0.drop_job(&mut state, id);
        }
    }

    /// Keeps a file that can harm the computer.
    pub fn keep(&self, id: u32) {
        let mut state = self.0.lock();
        let Some(job) = state.jobs.get_mut(&id).filter(|job| job.status == Status::Unsure) else { return };
        job.plan.kept = true;
        // Only the last step is left, so it does not wait for its turn.
        self.0.run(id, job);
    }

    /// Moves a download within the queue: -1 is one place up, 1 is one place down.
    pub fn move_in_queue(&self, id: u32, places: i32) {
        let queue = &mut self.0.lock().queue;
        let Some(at) = queue.iter().position(|&queued| queued == id) else { return };
        let to = (at as i64 + i64::from(places)).clamp(0, queue.len() as i64 - 1) as usize;
        let id = queue.remove(at);
        queue.insert(to, id);
    }

    /// Lets downloads run, or makes them wait for the schedule. Those that would have to start
    /// from zero again go on until they are over.
    pub fn set_open(&self, is_open: bool) {
        let mut state = self.0.lock();
        if state.is_closed != is_open {
            return;
        }
        state.is_closed = !is_open;
        if is_open {
            return self.0.fill_places(&mut state);
        }
        for job in state.jobs.values_mut() {
            let waits = job.status == Status::Running && job.plan.resumable && !job.ignores_schedule;
            if waits && job.run.as_ref().is_some_and(|run| !run.is_halted()) {
                job.again = true;
                job.halt();
            }
        }
    }

    /// Starts a download although the schedule makes the others wait.
    pub fn start_anyway(&self, id: u32) {
        let mut state = self.0.lock();
        if let Some(job) = state.jobs.get_mut(&id) {
            job.ignores_schedule = true;
            self.0.fill_places(&mut state);
        }
    }

    pub fn queue(&self) -> Vec<u32> {
        self.0.lock().queue.clone()
    }

    /// Lets the next download of the same size go on with this one. `false` takes that back.
    pub fn await_link(&self, id: u32, awaits: bool) {
        let mut state = self.0.lock();
        let Some(job) = state.jobs.get_mut(&id) else { return };
        if matches!(job.status, Status::Paused | Status::Failed) {
            job.awaits_link = awaits.then(|| Instant::now() + AWAIT_LINK);
            (self.0.report)(job.report(id));
        }
    }

    /// Finds the download that waits for a new link to a file of this size.
    pub fn awaiting(&self, total: u64) -> Option<u32> {
        let state = self.0.lock();
        let waits = |job: &Job| {
            job.awaits_link.is_some_and(|until| Instant::now() < until) && job.plan.total == Some(total)
        };
        state.jobs.iter().find(|(_, job)| waits(job)).map(|(&id, _)| id)
    }

    /// Takes back the waiting for new links whose time is up.
    pub fn forget_late_links(&self) {
        let now = Instant::now();
        for (&id, job) in self.0.lock().jobs.iter_mut() {
            if job.awaits_link.is_some_and(|until| until <= now) {
                job.awaits_link = None;
                (self.0.report)(job.report(id));
            }
        }
    }

    /// Asks a server about a file in the background. The answer comes from another thread.
    pub fn look_up(&self, url: String, page: String, login: Login, answer: impl FnOnce(Result<Found, String>) + Send + 'static) {
        std::thread::spawn(move || {
            let found = Stop::default().during(|| look_up(&agent(SHORT_SILENCE), &url, &page, &login));
            answer(found.map_err(|failure| failure.text));
        });
    }

    /// Works out the checksum of a finished file. `like` decides on the method by its length.
    pub fn check_sum(&self, id: u32, path: PathBuf, like: &str) {
        let shared = Arc::clone(&self.0);
        let length = like.trim().len();
        std::thread::spawn(move || {
            let result = match length {
                32 => sum_of::<md5::Md5>(&path).map(|sum| ("MD5", sum)),
                40 => sum_of::<sha1::Sha1>(&path).map(|sum| ("SHA-1", sum)),
                _ => sum_of::<sha2::Sha256>(&path).map(|sum| ("SHA-256", sum)),
            };
            (shared.report)(Event::Sum { id, result: result.map_err(|err| err.to_string()) });
        });
    }

    /// Pauses everything and writes it down before Zivar closes. Downloads that cannot go on
    /// later start from zero then.
    pub fn rest(&self) {
        let mut state = self.0.lock();
        state.queue.clear();
        for job in state.jobs.values_mut() {
            job.again = false;
            // Nothing of these may stay behind.
            job.dropped |= job.private;
            job.halt();
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        while state.jobs.values().any(|job| job.run.is_some()) && Instant::now() < deadline {
            let left = deadline.saturating_duration_since(Instant::now());
            state = match self.0.stopped.wait_timeout(state, left) {
                Ok((state, _)) => state,
                Err(_) => return,
            };
        }
        let private: Vec<u32> = state.jobs.iter().filter(|(_, job)| job.private).map(|(&id, _)| id).collect();
        for id in private {
            self.0.drop_job(&mut state, id);
        }
        // The next Zivar may open right now. A thread that is just ending would hold the lock for a
        // moment longer, and without the lock that Zivar shows none of these downloads.
        if let Some(lock) = self.0.lock.as_ref().filter(|_| state.jobs.values().all(|job| job.run.is_none())) {
            let _ = lock.unlock();
        }
    }
}

impl Job {
    fn new(plan: Plan, login: Login, status: Status, private: bool) -> Self {
        Self {
            plan,
            login,
            status,
            error: String::new(),
            private,
            run: None,
            dropped: false,
            again: false,
            awaits_link: None,
            ignores_schedule: false,
        }
    }

    fn halt(&self) {
        if let Some(run) = &self.run {
            run.halt();
        }
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        open(&self.state)
    }

    fn plan_file(&self, id: u32) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    fn save(&self, id: u32, job: &Job) {
        if !job.private {
            self.save_plan(id, &job.plan);
        }
    }

    fn save_plan(&self, id: u32, plan: &Plan) {
        if self.lock.is_none() {
            return;
        }
        if let Ok(text) = serde_json::to_vec(plan) {
            let _ = sealed::write(&self.plan_file(id), &text);
        }
    }

    /// Starts downloads for as long as there are places.
    fn fill_places(self: &Arc<Self>, state: &mut State) {
        let places = usize::from(open(&self.settings).at_once);
        while state.jobs.values().filter(|job| job.run.is_some()).count() < places {
            let may_run = |id| !state.is_closed || state.jobs.get(id).is_none_or(|job| job.ignores_schedule);
            let Some(at) = state.queue.iter().position(may_run) else { return };
            let id = state.queue.remove(at);
            if let Some(job) = state.jobs.get_mut(&id) {
                self.run(id, job);
            }
        }
    }

    fn run(self: &Arc<Self>, id: u32, job: &mut Job) {
        let run = Arc::new(Run::new(&job.plan));
        job.run = Some(Arc::clone(&run));
        job.status = Status::Running;
        (self.report)(job.report(id));
        let shared = Arc::clone(self);
        let (mut plan, login, private) = (job.plan.clone(), job.login.clone(), job.private);
        std::thread::spawn(move || {
            let work = std::panic::AssertUnwindSafe(|| match plan.video {
                Some(_) => shared.download_video(id, &mut plan, &login, private, &run),
                None => shared.download(id, &mut plan, &login, private, &run),
            });
            let end = std::panic::catch_unwind(work)
                .unwrap_or_else(|_| End::Failed("Something went wrong inside Zivar".into()));
            shared.finish(id, plan, end);
        });
    }

    fn finish(self: &Arc<Self>, id: u32, plan: Plan, end: End) {
        let mut state = self.lock();
        let Some(job) = state.jobs.get_mut(&id) else { return };
        job.run = None;
        job.plan = plan;
        if let End::Done = end {
            // Even when it was cancelled at the last moment, the file is there now.
            let job = state.jobs.remove(&id).expect("it was there");
            downloads::release(&job.plan.path);
            self.forget_plan(id);
            (self.report)(job.report_as(id, downloads::DONE));
        } else if job.dropped {
            self.drop_job(&mut state, id);
        } else {
            job.status = match end {
                End::Failed(error) => {
                    job.error = error;
                    Status::Failed
                }
                End::Unsure => Status::Unsure,
                _ => Status::Paused,
            };
            let goes_on = std::mem::take(&mut job.again) && job.status == Status::Paused;
            if goes_on {
                job.status = Status::Queued;
            }
            self.save(id, job);
            (self.report)(job.report(id));
            if goes_on && state.is_closed {
                // It was busy, so it is the first when the schedule opens again.
                state.queue.insert(0, id);
            } else if goes_on {
                state.queue.push(id);
            }
        }
        self.fill_places(&mut state);
        self.stopped.notify_all();
    }

    fn drop_job(&self, state: &mut State, id: u32) {
        if let Some(job) = state.jobs.remove(&id) {
            self.throw_away(id, &job.plan);
            (self.report)(job.report_as(id, downloads::CANCELED));
        }
    }

    fn throw_away(&self, id: u32, plan: &Plan) {
        if !plan.path.as_os_str().is_empty() {
            let _ = match plan.video {
                Some(_) => std::fs::remove_dir_all(plan.part_path()),
                None => std::fs::remove_file(plan.part_path()),
            };
            downloads::release(&plan.path);
        }
        self.forget_plan(id);
    }

    fn forget_plan(&self, id: u32) {
        if self.lock.is_some() {
            sealed::remove(&self.plan_file(id));
        }
    }
}

enum End {
    Done,
    Halted,
    Unsure,
    Failed(String),
}

impl From<Failure> for End {
    fn from(failure: Failure) -> Self {
        Self::Failed(failure.text)
    }
}

/// Why a request came to nothing.
#[derive(Debug, Clone)]
struct Failure {
    text: String,
    /// Whether it can work a moment later.
    may_pass: bool,
    /// The address no longer works, but the one before the redirects may lead to a new one.
    is_stale: bool,
    /// The server answered, but with a refusal.
    is_refusal: bool,
    /// How long the server asks to wait.
    wait: Option<Duration>,
}

impl Failure {
    fn new(text: impl Into<String>, may_pass: bool) -> Self {
        Self { text: text.into(), may_pass, is_stale: false, is_refusal: false, wait: None }
    }

    fn of(err: ureq::Error) -> Self {
        let text = match &err {
            ureq::Error::HostNotFound => "The server could not be found".to_string(),
            ureq::Error::Timeout(_) => "The server did not answer in time".to_string(),
            ureq::Error::Io(err) if err.kind() == ErrorKind::ConnectionRefused => "The server refused the connection".to_string(),
            ureq::Error::Tls(_) | ureq::Error::NativeTls(_) => {
                return Self::new(format!("No secure connection: {err}"), false);
            }
            err => format!("The connection was lost ({err})"),
        };
        Self::new(text, true)
    }

    fn of_status<T>(response: &Response<T>) -> Self {
        let status = response.status();
        let text = match status.as_u16() {
            401 | 403 => "The website does not allow this download. Open the page again and use a new link".to_string(),
            404 | 410 => "The file is no longer there. Open the page again and use a new link".to_string(),
            407 => "The proxy asks for a password".to_string(),
            429 => "The website asks to slow down".to_string(),
            500.. => format!("The website has a problem (error {})", status.as_u16()),
            code => format!("The website refused the download (error {code})"),
        };
        let wait = response.headers().get(header::RETRY_AFTER).and_then(|value| value.to_str().ok()?.parse().ok());
        Self {
            may_pass: status.is_server_error() || matches!(status.as_u16(), 408 | 425 | 429),
            is_stale: matches!(status.as_u16(), 401 | 403 | 404 | 410),
            is_refusal: true,
            wait: wait.map(|seconds| Duration::from_secs(seconds).min(Duration::from_secs(120))),
            text,
        }
    }

    fn of_file(err: &io::Error) -> Self {
        let text = match err.kind() {
            ErrorKind::StorageFull => "There is not enough room on the disk".to_string(),
            ErrorKind::PermissionDenied => "Zivar may not write in this folder".to_string(),
            _ => format!("The file could not be written: {err}"),
        };
        Self::new(text, false)
    }

    fn pause(&self, failures: u32) -> Duration {
        let usual = Duration::from_secs(1 << failures.saturating_sub(1).min(5));
        self.wait.unwrap_or(usual).max(usual.min(Duration::from_secs(1)))
    }
}

fn agent(silence: Duration) -> ureq::Agent {
    agent_through(silence, None)
}

fn agent_through(silence: Duration, network: Option<Network>) -> ureq::Agent {
    let config = ureq::config::Config::builder()
        .http_status_as_error(false)
        // Zivar follows them itself, to keep cookies from other websites.
        .max_redirects(0)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(silence))
        .timeout_per_read(Some(silence))
        .tls_config(crate::api_client::tls(true));
    api_connect::agent_through(config, network)
}

fn get(agent: &ureq::Agent, address: &str, page: &str, cookies: &str, user_agent: &str, range: Option<(String, &str)>) -> Result<Response<ureq::Body>, Failure> {
    // `cookies` already has those that belong to the address.
    agent.cookie_jar_lock().clear();
    let mut request = agent.get(address).header(header::ACCEPT, "*/*").header(header::ACCEPT_ENCODING, "identity");
    if !cookies.is_empty() {
        request = request.header(header::COOKIE, cookies);
    }
    if !user_agent.is_empty() {
        request = request.header(header::USER_AGENT, user_agent);
    }
    if let Some(page) = rules::referrer_for(page, address) {
        request = request.header(header::REFERER, page);
    }
    if let Some((range, unless_changed)) = range {
        request = request.header(header::RANGE, range);
        if !unless_changed.is_empty() {
            request = request.header(header::IF_RANGE, unless_changed);
        }
    }
    request.call().map_err(Failure::of)
}

/// Asks for an address and goes where its redirects lead. Returns the answer with the final
/// address and the cookies for it.
fn follow(agent: &ureq::Agent, url: &str, page: &str, login: &Login, range: Option<&str>) -> Result<(Response<ureq::Body>, Url, String), Failure> {
    let mut address = Url::parse(url).map_err(|_| Failure::new("This is not a valid address", false))?;
    let mut cookies = login.cookies.clone();
    for _ in 0..=MAX_REDIRECTS {
        if !matches!(address.scheme(), "http" | "https") {
            return Err(Failure::new("Only http and https addresses can be downloaded", false));
        }
        let response = get(agent, address.as_str(), page, &cookies, &login.user_agent, range.map(|range| (range.to_string(), "")))?;
        let target = text(&response, header::LOCATION).filter(|_| response.status().is_redirection());
        let next = match target {
            Some(target) => address.join(target).map_err(|_| Failure::new("The website sent a broken address", false))?,
            None => {
                add_cookies(&mut cookies, &response);
                return Ok((response, address, cookies));
            }
        };
        if address.scheme() == "https" && next.scheme() == "http" {
            return Err(Failure::new("The website leads to an address that is not secure", false));
        }
        if next.origin() == address.origin() {
            add_cookies(&mut cookies, &response);
        } else {
            cookies.clear();
        }
        address = next;
    }
    Err(Failure::new("The website sends the download around in circles", false))
}

/// Asks for the first byte, which tells everything about the file and whether parts work.
fn look_up(agent: &ureq::Agent, url: &str, page: &str, login: &Login) -> Result<Found, Failure> {
    let (response, address, cookies) = follow(agent, url, page, login, Some("bytes=0-0"))?;
    match response.status() {
        StatusCode::OK | StatusCode::PARTIAL_CONTENT => Ok(describe(&response, address.into(), cookies)),
        // An empty file has no first byte.
        StatusCode::RANGE_NOT_SATISFIABLE if text(&response, header::CONTENT_RANGE) == Some("bytes */0") => {
            let mut found = describe(&response, address.into(), cookies);
            (found.total, found.resumable) = (Some(0), false);
            Ok(found)
        }
        _ => Err(Failure::of_status(&response)),
    }
}

/// What lies at an address of a website.
#[derive(Debug, PartialEq)]
pub enum Page {
    /// A page, with the address that it really has.
    Text { address: String, html: String },
    File { name: String, total: Option<u64> },
}

/// Reads pages of a website one after the other. `stop` ends the request that runs.
pub struct PageReader {
    agent: ureq::Agent,
    login: Login,
    pub stop: Stop,
}

impl PageReader {
    pub fn new(login: Login) -> Self {
        Self { agent: agent(SHORT_SILENCE), login, stop: Stop::default() }
    }

    /// `signs_in` is only for pages of the website that the sign-ins belong to.
    pub fn read(&self, url: &str, page: &str, signs_in: bool, longest: u64) -> Result<Page, String> {
        let stranger = Login { cookies: String::new(), user_agent: self.login.user_agent.clone() };
        let read = || {
            let (response, address, cookies) = follow(&self.agent, url, page, if signs_in { &self.login } else { &stranger }, None)?;
            if !response.status().is_success() {
                return Err(Failure::of_status(&response));
            }
            let found = describe(&response, address.into(), cookies);
            let is_page = found.name.is_none() && (found.mime.is_empty() || found.mime.contains("html") || found.mime.contains("xml"));
            if !is_page {
                return Ok(Page::File { name: found.file_name(), total: text(&response, header::CONTENT_LENGTH).and_then(|length| length.parse().ok()) });
            }
            let mut html = Vec::new();
            // The start is of use even when the rest gets lost.
            let _ = response.into_body().into_reader().take(longest).read_to_end(&mut html);
            Ok(Page::Text { address: found.address, html: String::from_utf8_lossy(&html).into_owned() })
        };
        self.stop.during(read).map_err(|failure| failure.text)
    }
}

/// Reads the first part of a text on the web, for a look at what it is.
pub fn read_start(url: &str, page: &str, login: &Login) -> Option<String> {
    let agent = agent(SHORT_SILENCE);
    let found = look_up(&agent, url, page, login).ok()?;
    let response = get(&agent, &found.address, page, &found.cookies, &login.user_agent, None).ok()?;
    let mut text = Vec::new();
    response.into_body().into_reader().take(64 * 1024).read_to_end(&mut text).ok()?;
    Some(String::from_utf8_lossy(&text).into_owned())
}

fn text<T>(response: &Response<T>, name: header::HeaderName) -> Option<&str> {
    response.headers().get(name)?.to_str().ok()
}

fn add_cookies<T>(cookies: &mut String, response: &Response<T>) {
    for value in response.headers().get_all(header::SET_COOKIE).iter().filter_map(|value| value.to_str().ok()) {
        let pair = value.split(';').next().unwrap_or_default().trim();
        let Some((name, _)) = pair.split_once('=') else { continue };
        let kept = cookies.split("; ").filter(|old| !old.is_empty() && old.split('=').next() != Some(name));
        *cookies = kept.chain([pair]).collect::<Vec<_>>().join("; ");
    }
}

fn describe<T>(response: &Response<T>, address: String, cookies: String) -> Found {
    // A weak ETag stands for files that only look the same.
    let etag = text(response, header::ETAG).filter(|etag| !etag.starts_with("W/")).unwrap_or_default().to_string();
    let modified = text(response, header::LAST_MODIFIED).unwrap_or_default().to_string();
    // Without a length ureq unpacks the answer on the way, so its bytes are not those of the file.
    let is_plain = response.headers().contains_key(header::CONTENT_LENGTH);
    let part = text(response, header::CONTENT_RANGE).and_then(read_range).filter(|&(start, _)| start == 0 && is_plain);
    let total = match response.status() {
        StatusCode::PARTIAL_CONTENT => part.map(|(_, total)| total),
        _ => text(response, header::CONTENT_LENGTH).and_then(|length| length.parse().ok()),
    };
    let mime = text(response, header::CONTENT_TYPE).and_then(|mime| mime.split(';').next()).unwrap_or_default();
    // Some servers write UTF-8 straight into this header.
    let name = response.headers().get(header::CONTENT_DISPOSITION).map(|value| String::from_utf8_lossy(value.as_bytes()));
    Found {
        address,
        cookies,
        total,
        resumable: part.is_some() && !(etag.is_empty() && modified.is_empty()),
        etag,
        modified,
        name: name.and_then(|name| rules::name_from_header(&name)),
        mime: mime.trim().to_ascii_lowercase(),
    }
}

/// Reads the first byte and the size of the whole file from a Content-Range header.
fn read_range(value: &str) -> Option<(u64, u64)> {
    let (range, total) = value.strip_prefix("bytes ")?.split_once('/')?;
    Some((range.split_once('-')?.0.trim().parse().ok()?, total.trim().parse().ok()?))
}

/// The threads of one download, and what they share.
struct Run {
    is_halted: Mutex<bool>,
    halted: Condvar,
    parts: Mutex<Vec<Part>>,
    /// What each connection is doing, to end it at once.
    stops: Mutex<Vec<Stop>>,
    /// Ends the program that gets a video.
    video: video::Stopper,
    failure: Mutex<Option<Failure>>,
}

fn open<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Run {
    fn new(plan: &Plan) -> Self {
        Self {
            is_halted: Mutex::new(false),
            halted: Condvar::new(),
            parts: Mutex::new(plan.parts.clone()),
            stops: Mutex::default(),
            video: video::Stopper::default(),
            failure: Mutex::default(),
        }
    }

    fn halt(&self) {
        *open(&self.is_halted) = true;
        self.halted.notify_all();
        self.video.stop();
        self.hang_up();
    }

    fn hang_up(&self) {
        // Stopping can take a moment, so the list is not kept meanwhile.
        let stops = open(&self.stops).clone();
        stops.iter().for_each(Stop::stop);
    }

    fn is_halted(&self) -> bool {
        *open(&self.is_halted)
    }

    fn has_failed(&self) -> bool {
        open(&self.failure).is_some()
    }

    fn is_over(&self) -> bool {
        self.is_halted() || self.has_failed()
    }

    fn fail(&self, failure: Failure) {
        open(&self.failure).get_or_insert(failure);
        self.halted.notify_all();
        self.hang_up();
    }

    /// Waits, but no longer than until the download has to stop. Tells whether it may go on.
    fn sleep(&self, time: Duration) -> bool {
        let deadline = Instant::now() + time;
        let mut is_halted = open(&self.is_halted);
        while !*is_halted && !self.has_failed() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return true;
            }
            // Another connection can fail right before the wait, so it looks up now and then.
            is_halted = match self.halted.wait_timeout(is_halted, left.min(Duration::from_millis(500))) {
                Ok((is_halted, _)) => is_halted,
                Err(_) => return false,
            };
        }
        false
    }

    /// Runs one request that `halt` can end.
    fn request<T>(&self, line: usize, run: impl FnOnce() -> T) -> T {
        let stop = Stop::default();
        {
            let mut stops = open(&self.stops);
            if stops.len() <= line {
                stops.resize_with(line + 1, Stop::default);
            }
            stops[line] = stop.clone();
        }
        if self.is_over() {
            stop.stop();
        }
        stop.during(run)
    }

    /// Finds work for a connection: a part that nobody gets, or else half of the largest one.
    fn take_part(&self, can_divide: bool) -> Option<usize> {
        let mut parts = open(&self.parts);
        if let Some(at) = parts.iter().position(|part| !part.is_busy && part.left() > 0) {
            parts[at].is_busy = true;
            return Some(at);
        }
        let at = (0..parts.len()).max_by_key(|&at| parts[at].left())?;
        let part = parts[at];
        if !can_divide || part.left() < 2 * SMALLEST_PART {
            return None;
        }
        let middle = part.next + part.left() / 2;
        parts[at].end = middle;
        parts.push(Part { next: middle, end: part.end, is_busy: true });
        Some(parts.len() - 1)
    }
}

impl Shared {
    fn download(self: &Arc<Self>, id: u32, plan: &mut Plan, login: &Login, private: bool, run: &Arc<Run>) -> End {
        let agent = agent(SILENCE);
        let mut failures = 0;
        let mut looked_again = false;
        if plan.is_complete() && !plan.part_path().exists() {
            plan.parts.clear();
        }
        while !plan.is_complete() {
            let found = match run.request(0, || look_up(&agent, &plan.url, &plan.page, login)) {
                Ok(found) => found,
                Err(_) if run.is_halted() => return End::Halted,
                Err(failure) => {
                    failures += 1;
                    if !failure.may_pass || failures >= MAX_FAILURES {
                        return failure.into();
                    }
                    if !run.sleep(failure.pause(failures)) {
                        return End::Halted;
                    }
                    continue;
                }
            };
            if run.is_halted() {
                return End::Halted;
            }
            let settings = open(&self.settings).clone();
            if let Err(error) = plan.update(&found, settings.connections.into()) {
                return End::Failed(error);
            }
            plan.choose_path(&found, settings.kind_folders);
            let file = match create(&plan.part_path(), plan.total) {
                Ok(file) => Arc::new(file),
                Err(err) => return Failure::of_file(&err).into(),
            };
            open(&run.parts).clone_from(&plan.parts);
            if !private {
                self.save_plan(id, plan);
            }
            {
                let mut state = self.lock();
                if let Some(job) = state.jobs.get_mut(&id) {
                    job.plan = plan.clone();
                    (self.report)(job.report(id));
                }
            }

            let before = plan.received();
            self.transfer(id, plan, login, private, run, &agent, &found, &file);
            for part in &mut plan.parts {
                part.is_busy = false;
            }
            if run.is_halted() && !plan.is_complete() {
                return End::Halted;
            }
            let failure = open(&run.failure).take();
            match failure {
                // Links to file servers often work only for some minutes, so the first address
                // gets another chance after the download got somewhere with this one.
                Some(failure) if failure.is_stale && (plan.received() > before || !looked_again) => looked_again = true,
                Some(failure) => return failure.into(),
                None if plan.is_complete() => {}
                None => return End::Failed("The connection was lost".into()),
            }
        }
        if !plan.kept && cfg!(target_os = "windows") && downloads::can_harm(&plan.path) {
            return End::Unsure;
        }
        match put_in_place(plan, &plan.part_path(), private) {
            Ok(()) => End::Done,
            Err(err) => Failure::of_file(&err).into(),
        }
    }

    /// Lets yt-dlp get a video into a folder beside the final file, where it finds everything again
    /// after a pause.
    fn download_video(self: &Arc<Self>, id: u32, plan: &mut Plan, login: &Login, private: bool, run: &Run) -> End {
        let Some(tools) = video_tools::find() else {
            return End::Failed("The additional tools are gone. Choose Download video on the page to get them again".into());
        };
        let settings = open(&self.settings).clone();
        if plan.path.as_os_str().is_empty() {
            plan.set_path(downloads::claim(&plan.dir_for(settings.kind_folders), &plan.name));
        }
        let dir = plan.part_path();
        if let Err(err) = std::fs::create_dir_all(&dir) {
            return Failure::of_file(&err).into();
        }
        if !private {
            self.save_plan(id, plan);
        }
        {
            let mut state = self.lock();
            if let Some(job) = state.jobs.get_mut(&id) {
                job.plan = plan.clone();
                (self.report)(job.report(id));
            }
        }
        let mut failures = 0;
        let file = loop {
            let video = plan.video.clone().unwrap_or_default();
            let before = video.received;
            let order = video::Order {
                address: &plan.url,
                page: &plan.page,
                login,
                plan: &video,
                dir: &dir,
                connections: settings.connections,
                speed_limit: u64::from(open(&self.settings).speed_limit) * 1024,
                private,
            };
            let mut last = (before, plan.total);
            let result = video::download(&tools, &order, &run.video, |progress| {
                last = (progress.received, Some(progress.total));
                if !run.is_halted() {
                    let (received, total) = (progress.received, Some(progress.total));
                    (self.report)(Event::Progress { id, received, total, speed: progress.speed, connections: 0, networks: Arc::default() });
                }
            });
            plan.total = last.1;
            if let Some(video) = &mut plan.video {
                video.received = last.0;
            }
            if run.is_halted() {
                return End::Halted;
            }
            let failure = match result {
                Ok(file) => break file,
                Err(failure) => Failure::new(failure.text, failure.may_pass),
            };
            if let Some(video) = &mut plan.video
                && video.answer.take().is_some()
            {
                // It may have become too old, so the website has to be asked again.
                continue;
            }
            failures = if last.0 > before { 1 } else { failures + 1 };
            // yt-dlp itself has already tried several times.
            if !failure.may_pass || failures > 3 {
                return failure.into();
            }
            if !run.sleep(failure.pause(failures)) {
                return End::Halted;
            }
        };
        let extension = file.extension().unwrap_or_default().to_string_lossy().into_owned();
        if !rules::extension(&plan.name).eq_ignore_ascii_case(&extension) {
            // The website had this quality only in another format.
            let stem = plan.name.rsplit_once('.').map_or(plan.name.as_str(), |(stem, _)| stem);
            let path = downloads::claim(plan.path.parent().unwrap_or(Path::new("")), &format!("{stem}.{extension}"));
            downloads::release(&plan.path);
            plan.set_path(path);
        }
        let size = file.metadata().map_or(0, |file| file.len());
        if let Err(err) = put_in_place(plan, &file, private) {
            return Failure::of_file(&err).into();
        }
        let _ = std::fs::remove_dir_all(&dir);
        plan.total = Some(size);
        if let Some(video) = &mut plan.video {
            video.received = size;
        }
        End::Done
    }

    /// Prepares the networks that reach the server, with their names when there are several.
    fn agents_for(&self, plan: &Plan, login: &Login, run: &Run, usual: &ureq::Agent, found: &Found) -> (Vec<ureq::Agent>, Arc<[String]>) {
        let is_worth_it = plan.resumable && plan.total.is_some_and(|total| total >= SMALLEST_FOR_NETWORKS);
        let host = Url::parse(&found.address).ok().and_then(|url| url.host_str().map(str::to_string)).unwrap_or_default();
        let settings = open(&self.settings).clone();
        let networks = if is_worth_it { open(&self.networks)(&settings, &host) } else { Vec::new() };
        if networks.len() < 2 {
            return (vec![usual.clone()], Arc::default());
        }
        let reaches = |line: usize, network: &Network| {
            let look = || get(&agent_through(SHORT_SILENCE, Some(network.clone())), &found.address, &plan.page, &found.cookies, &login.user_agent, Some(("bytes=0-0".to_string(), "")));
            run.request(line, look).is_ok_and(|response| response.status() == StatusCode::PARTIAL_CONTENT)
        };
        let reachable: Vec<bool> = std::thread::scope(|scope| {
            let looks: Vec<_> = networks.iter().enumerate().map(|(line, network)| scope.spawn(move || reaches(line, network))).collect();
            looks.into_iter().map(|look| look.join().unwrap_or(false)).collect()
        });
        let networks: Vec<Network> = networks.into_iter().zip(reachable).filter(|(_, is_reachable)| *is_reachable).map(|(network, _)| network).collect();
        if networks.len() < 2 {
            return (vec![usual.clone()], Arc::default());
        }
        let names = networks.iter().map(|network| network.name.clone()).collect();
        (networks.into_iter().map(|network| agent_through(SILENCE, Some(network))).collect(), names)
    }

    /// Gets the parts that are missing. Afterwards `run.failure` tells what went wrong.
    #[allow(clippy::too_many_arguments)]
    fn transfer(self: &Arc<Self>, id: u32, plan: &mut Plan, login: &Login, private: bool, run: &Arc<Run>, agent: &ureq::Agent, found: &Found, file: &Arc<File>) {
        let (agents, names) = self.agents_for(plan, login, run, agent, found);
        let lines = if plan.resumable { usize::from(open(&self.settings).connections).max(1) * agents.len() } else { 1 };
        let context = Arc::new(Transfer {
            shared: Arc::clone(self),
            run: Arc::clone(run),
            agents,
            found: found.clone(),
            page: plan.page.clone(),
            user_agent: login.user_agent.clone(),
            file: Arc::clone(file),
        });
        let threads: Vec<_> = (0..lines)
            .filter_map(|line| {
                let context = Arc::clone(&context);
                std::thread::Builder::new().stack_size(512 * 1024).spawn(move || context.work(line)).ok()
            })
            .collect();
        let (mut speed, mut last, mut last_time, mut saved) = (Speed::default(), plan.received(), Instant::now(), Instant::now());
        while threads.iter().any(|thread| !thread.is_finished()) {
            // Wakes up early once it is all over, so small files do not wait for the next look.
            for _ in 0..REPORT_INTERVAL.as_millis() / 20 {
                std::thread::sleep(Duration::from_millis(20));
                if threads.iter().all(|thread| thread.is_finished()) {
                    break;
                }
            }
            plan.parts = open(&run.parts).clone();
            let received = plan.received();
            let connections = plan.parts.iter().filter(|part| part.is_busy).count();
            let speed = speed.add(received.saturating_sub(last), last_time.elapsed());
            (last, last_time) = (received, Instant::now());
            if !run.is_over() {
                (self.report)(Event::Progress { id, received, total: None, speed, connections, networks: Arc::clone(&names) });
            }
            if saved.elapsed() >= SAVE_INTERVAL && !private && plan.resumable && file.sync_data().is_ok() {
                self.save_plan(id, plan);
                saved = Instant::now();
            }
        }
        for thread in threads {
            if thread.join().is_err() {
                run.fail(Failure::new("Something went wrong inside Zivar", false));
            }
        }
        plan.parts = open(&run.parts).clone();
        // Only bytes that are really on the disk count after a power failure.
        let _ = file.sync_data();
    }
}

/// The speed of the last few seconds.
#[derive(Default)]
struct Speed(f64);

impl Speed {
    fn add(&mut self, bytes: u64, time: Duration) -> u64 {
        let now = bytes as f64 / time.as_secs_f64().max(0.001);
        self.0 = if self.0 == 0.0 { now } else { self.0 * 0.7 + now * 0.3 };
        self.0 as u64
    }
}

struct Transfer {
    shared: Arc<Shared>,
    run: Arc<Run>,
    /// One for each network, which the connections share.
    agents: Vec<ureq::Agent>,
    found: Found,
    page: String,
    user_agent: String,
    file: Arc<File>,
}

impl Transfer {
    /// The life of one connection: part after part until none is left.
    fn work(&self, line: usize) {
        let mut failures = 0;
        let mut network = line % self.agents.len();
        let mut buffer = vec![0; BUFFER];
        while !self.run.is_over() {
            let Some(at) = self.run.take_part(self.found.resumable) else { return };
            let start = open(&self.run.parts)[at].next;
            let result = self.run.request(line, || self.fetch(&self.agents[network], at, &mut buffer));
            let (progress, are_others_busy) = {
                let mut parts = open(&self.run.parts);
                parts[at].is_busy = false;
                (parts[at].next > start, parts.iter().any(|part| part.is_busy))
            };
            let Err(failure) = result else {
                failures = 0;
                continue;
            };
            if self.run.is_over() {
                return;
            }
            if progress && self.found.resumable {
                failures = 0;
            }
            failures += 1;
            // A network can go away while the others still work.
            if failures >= 2 && !failure.is_refusal {
                network = (network + 1) % self.agents.len();
            }
            // Many servers allow only some connections, so the others finish the work.
            if are_others_busy && (failure.is_refusal && !progress || failures >= MAX_FAILURES) {
                return;
            }
            if !failure.may_pass || failures >= MAX_FAILURES {
                return self.run.fail(failure);
            }
            if !self.run.sleep(failure.pause(failures)) {
                return;
            }
        }
    }

    fn fetch(&self, agent: &ureq::Agent, at: usize, buffer: &mut [u8]) -> Result<(), Failure> {
        let found = &self.found;
        let part = {
            let mut parts = open(&self.run.parts);
            if !found.resumable {
                // The server only sends the file from the start.
                parts[at].next = 0;
            }
            parts[at]
        };
        let unless_changed = if found.etag.is_empty() { &found.modified } else { &found.etag };
        let range = found.resumable.then(|| (format!("bytes={}-{}", part.next, part.end - 1), unless_changed.as_str()));
        let response = get(agent, &found.address, &self.page, &found.cookies, &self.user_agent, range)?;
        let is_as_asked = if found.resumable {
            response.status() == StatusCode::PARTIAL_CONTENT
                && text(&response, header::CONTENT_RANGE).and_then(read_range) == found.total.map(|total| (part.next, total))
        } else {
            response.status() == StatusCode::OK
        };
        if !is_as_asked {
            return Err(match response.status() {
                StatusCode::OK | StatusCode::PARTIAL_CONTENT | StatusCode::RANGE_NOT_SATISFIABLE => {
                    Failure::new("The file changed on the website. Try again to get the new one", false)
                }
                _ => Failure::of_status(&response),
            });
        }
        let mut body = response.into_body().into_with_config().limit(u64::MAX).reader();
        loop {
            let chunk = self.shared.limiter.chunk(buffer.len());
            let read = match body.read(&mut buffer[..chunk]) {
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                read => read.map_err(|err| Failure::of(ureq::Error::from(err)))?,
            };
            if self.run.is_over() {
                return Err(Failure::new("Stopped", true));
            }
            // The end moves closer when another connection takes over a half.
            let Part { next, end, .. } = open(&self.run.parts)[at];
            if read == 0 {
                if end == UNKNOWN_END {
                    // An earlier attempt may have got further.
                    self.file.set_len(next).map_err(|err| Failure::of_file(&err))?;
                    open(&self.run.parts)[at].end = next;
                    return Ok(());
                }
                return if next == end { Ok(()) } else { Err(Failure::new("The connection was lost", true)) };
            }
            let count = end.saturating_sub(next).min(read as u64);
            write_at(&self.file, &buffer[..count as usize], next).map_err(|err| Failure::of_file(&err))?;
            let is_done = {
                let mut parts = open(&self.run.parts);
                parts[at].next += count;
                parts[at].left() == 0
            };
            if is_done {
                return Ok(());
            }
            let wait = self.shared.limiter.take(read);
            if !wait.is_zero() && !self.run.sleep(wait) {
                return Err(Failure::new("Stopped", true));
            }
        }
    }
}

/// Keeps all connections together below the speed limit.
struct Limiter {
    /// Bytes per second. Zero for no limit.
    rate: AtomicU64,
    next: Mutex<Instant>,
}

impl Default for Limiter {
    fn default() -> Self {
        Self { rate: AtomicU64::new(0), next: Mutex::new(Instant::now()) }
    }
}

impl Limiter {
    fn set(&self, rate: u64) {
        self.rate.store(rate, Ordering::Relaxed);
        *open(&self.next) = Instant::now();
    }

    /// How much to read at once, so that a slow download still moves evenly.
    fn chunk(&self, most: usize) -> usize {
        match self.rate.load(Ordering::Relaxed) {
            0 => most,
            rate => ((rate / 8) as usize).clamp(1024, most),
        }
    }

    /// Accounts for bytes that came in, and tells how long to wait before the next ones.
    fn take(&self, bytes: usize) -> Duration {
        let rate = self.rate.load(Ordering::Relaxed);
        if rate == 0 {
            return Duration::ZERO;
        }
        let now = Instant::now();
        let mut next = open(&self.next);
        *next = (*next).max(now) + Duration::from_secs_f64(bytes as f64 / rate as f64);
        next.saturating_duration_since(now)
    }
}

/// Opens the file that takes the parts, at its full size from the start.
fn create(path: &Path, total: Option<u64>) -> io::Result<File> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let file = File::options().write(true).create(true).truncate(false).open(path)?;
    if file.metadata()?.len() != total.unwrap_or(0) {
        file.set_len(0)?;
        // Otherwise Windows fills everything before the last part with zeros first.
        #[cfg(target_os = "windows")]
        set_sparse(&file, true);
        file.set_len(total.unwrap_or(0))?;
    }
    Ok(file)
}

#[cfg(target_os = "windows")]
fn set_sparse(file: &File, is_sparse: bool) {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::{Foundation::HANDLE, System::IO::DeviceIoControl};
    const FSCTL_SET_SPARSE: u32 = 0x000900C4;
    let value = [u8::from(is_sparse)];
    let mut size = 0;
    // Drives without this, such as FAT ones, work without it as well.
    let _ = unsafe {
        DeviceIoControl(HANDLE(file.as_raw_handle()), FSCTL_SET_SPARSE, Some(value.as_ptr().cast()), 1, None, 0, Some(&mut size), None)
    };
}

fn write_at(file: &File, mut bytes: &[u8], mut offset: u64) -> io::Result<()> {
    while !bytes.is_empty() {
        #[cfg(target_os = "windows")]
        let written = std::os::windows::fs::FileExt::seek_write(file, bytes, offset);
        #[cfg(not(target_os = "windows"))]
        let written = std::os::unix::fs::FileExt::write_at(file, bytes, offset);
        match written {
            Ok(0) => return Err(ErrorKind::WriteZero.into()),
            Ok(count) => {
                bytes = &bytes[count..];
                offset += count as u64;
            }
            Err(err) if err.kind() == ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

/// Gives a whole file its real name.
fn put_in_place(plan: &mut Plan, part: &Path, private: bool) -> io::Result<()> {
    #[cfg(target_os = "windows")]
    if let Ok(file) = File::options().write(true).open(part) {
        set_sparse(&file, false);
    }
    mark_as_downloaded(part, if private { "" } else { &plan.url });
    // Something else may have taken the name meanwhile.
    if plan.path.symlink_metadata().is_ok() {
        let dir = plan.path.parent().unwrap_or(Path::new("")).to_path_buf();
        let path = downloads::claim(&dir, &plan.name);
        downloads::release(&plan.path);
        if let Err(err) = std::fs::rename(part, &path) {
            downloads::release(&path);
            downloads::claim_again(&plan.path);
            return Err(err);
        }
        plan.set_path(path);
        return Ok(());
    }
    std::fs::rename(part, &plan.path)
}

/// Tells Windows that a file comes from the internet, so that it checks programs before they run.
#[cfg(target_os = "windows")]
fn mark_as_downloaded(path: &Path, url: &str) {
    let mut stream = path.as_os_str().to_os_string();
    stream.push(":Zone.Identifier");
    let host = Url::parse(url).map_or("about:internet".to_string(), |url| url.origin().ascii_serialization() + "/");
    // Drives without NTFS cannot keep this.
    let _ = std::fs::write(stream, format!("[ZoneTransfer]\r\nZoneId=3\r\nHostUrl={host}\r\n"));
}

#[cfg(not(target_os = "windows"))]
fn mark_as_downloaded(_: &Path, _: &str) {}

fn sum_of<D: Digest>(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hash = D::new();
    let mut buffer = vec![0; BUFFER];
    loop {
        match file.read(&mut buffer)? {
            0 => break,
            read => hash.update(&buffer[..read]),
        }
    }
    Ok(hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Turns what a person typed or pasted into addresses. `[001-120]` and `[a-f]` stand for one
/// address each, and `limit` is the most that come out.
pub fn read_links(text: &str, limit: usize) -> Result<Vec<String>, String> {
    let mut links: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        for link in spread(word, limit)? {
            let url = Url::parse(&link).ok().filter(|url| matches!(url.scheme(), "http" | "https") && url.has_host());
            let Some(url) = url else { return Err(format!("This is not a web address: {link}")) };
            let url = String::from(url);
            if !links.contains(&url) {
                links.push(url);
            }
            if links.len() > limit {
                return Err(format!("Add at most {limit} links at once"));
            }
        }
    }
    if links.is_empty() { Err("Paste at least one link".into()) } else { Ok(links) }
}

fn spread(link: &str, limit: usize) -> Result<Vec<String>, String> {
    // The address of a server can have brackets as well, but no range in them.
    let ranges = link.match_indices('[').filter_map(|(open, _)| {
        let close = open + link[open..].find(']')?;
        let (from, to) = link[open + 1..close].split_once('-')?;
        Some((open, close, from, to))
    });
    for (open, close, from, to) in ranges {
        let is_number = |text: &str| (1..=9).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit());
        let is_letter = |text: &str| text.len() == 1 && text.as_bytes()[0].is_ascii_alphabetic();
        let steps: Vec<String> = if is_number(from) && is_number(to) {
            let (first, last) = (from.parse::<usize>().unwrap_or(0), to.parse::<usize>().unwrap_or(0));
            if last.saturating_sub(first) >= limit {
                return Err(format!("Add at most {limit} links at once"));
            }
            (first..=last).map(|n| format!("{n:0width$}", width = from.len())).collect()
        } else if is_letter(from) && is_letter(to) {
            (from.as_bytes()[0]..=to.as_bytes()[0]).map(|letter| char::from(letter).to_string()).collect()
        } else {
            continue;
        };
        if steps.is_empty() {
            return Err(format!("The range [{from}-{to}] runs backwards"));
        }
        let mut links = Vec::new();
        for step in steps {
            links.extend(spread(&format!("{}{step}{}", &link[..open], &link[close + 1..]), limit)?);
            if links.len() > limit {
                return Err(format!("Add at most {limit} links at once"));
            }
        }
        return Ok(links);
    }
    Ok(vec![link.to_string()])
}

#[cfg(test)]
#[path = "download_engine_tests.rs"]
mod tests;
