use super::*;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::sync::mpsc::{Receiver, channel};

const LONG: Duration = Duration::from_secs(20);

/// A small web server whose file and manners the tests choose.
#[derive(Default)]
struct Server {
    body: Mutex<Vec<u8>>,
    etag: Mutex<String>,
    disposition: Mutex<String>,
    has_no_ranges: AtomicBool,
    has_no_length: AtomicBool,
    /// Hangs up after so many bytes of an answer.
    hangs_up_after: AtomicUsize,
    /// Refuses more connections than this. Zero for no limit.
    most_connections: AtomicUsize,
    /// Milliseconds between two pieces of 64 KB.
    delay: AtomicU64,
    busy: AtomicUsize,
    /// The first line and the headers of each request.
    requests: Mutex<Vec<String>>,
    /// The addresses that asked, and those that get no answer.
    origins: Mutex<std::collections::HashSet<String>>,
    blocked: Mutex<Vec<String>>,
}

impl Server {
    fn start(size: usize) -> (Arc<Self>, String) {
        let server = Arc::new(Self::default());
        *open(&server.body) = (0..size).map(|i| (i.wrapping_mul(31) ^ (i >> 9)) as u8).collect();
        *open(&server.etag) = "\"one\"".into();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let shared = Arc::clone(&server);
        std::thread::spawn(move || {
            for socket in listener.incoming().flatten() {
                let server = Arc::clone(&shared);
                std::thread::spawn(move || server.serve(socket));
            }
        });
        (server, base)
    }

    fn serve(&self, socket: TcpStream) -> Option<()> {
        let mut input = BufReader::new(socket.try_clone().ok()?);
        let mut output = socket;
        loop {
            let mut request = String::new();
            while !request.ends_with("\r\n\r\n") {
                if input.read_line(&mut request).ok()? == 0 {
                    return None;
                }
            }
            let origin = output.peer_addr().ok()?.ip().to_string();
            if open(&self.blocked).contains(&origin) {
                return None;
            }
            open(&self.origins).insert(origin);
            open(&self.requests).push(request.clone());
            let busy = self.busy.fetch_add(1, Ordering::SeqCst) + 1;
            let result = self.answer(&request, &mut output, busy);
            self.busy.fetch_sub(1, Ordering::SeqCst);
            result?;
        }
    }

    fn answer(&self, request: &str, output: &mut TcpStream, busy: usize) -> Option<()> {
        let path = request.split(' ').nth(1)?;
        if path == "/gone" {
            return output.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n").ok();
        }
        if path == "/sign-in" {
            return output.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 2\r\n\r\nhi").ok();
        }
        if let Some(target) = path.strip_prefix("/to/") {
            let head = format!("HTTP/1.1 302 Found\r\nLocation: {target}\r\nSet-Cookie: ticket=7; Path=/\r\nContent-Length: 0\r\n\r\n");
            return output.write_all(head.as_bytes()).ok();
        }
        let most = self.most_connections.load(Ordering::SeqCst);
        if most > 0 && busy > most {
            return output.write_all(b"HTTP/1.1 503 Busy\r\nContent-Length: 0\r\n\r\n").ok();
        }
        let (body, etag) = (open(&self.body).clone(), open(&self.etag).clone());
        let header = |name: &str| {
            request.lines().find_map(|line| line.split_once(": ").filter(|(key, _)| key.eq_ignore_ascii_case(name))).map(|(_, value)| value)
        };
        let range = header("range")
            .filter(|_| !self.has_no_ranges.load(Ordering::SeqCst) && header("if-range").is_none_or(|value| value == etag))
            .and_then(|value| value.strip_prefix("bytes=")?.split_once('-'));
        let mut head = String::new();
        let (start, end) = match range {
            Some((start, end)) => (start.parse().ok()?, end.parse::<usize>().ok()? + 1),
            None => (0, body.len()),
        };
        head += if range.is_some() { "HTTP/1.1 206 Partial Content\r\n" } else { "HTTP/1.1 200 OK\r\n" };
        if range.is_some() {
            head += &format!("Content-Range: bytes {start}-{}/{}\r\n", end - 1, body.len());
        }
        if !etag.is_empty() {
            head += &format!("ETag: {etag}\r\n");
        }
        let disposition = open(&self.disposition).clone();
        if !disposition.is_empty() {
            head += &format!("Content-Disposition: {disposition}\r\n");
        }
        let has_no_length = self.has_no_length.load(Ordering::SeqCst);
        head += &if has_no_length { "Connection: close\r\n".into() } else { format!("Content-Length: {}\r\n", end - start) };
        output.write_all((head + "\r\n").as_bytes()).ok()?;
        let hangs_up_after = self.hangs_up_after.load(Ordering::SeqCst);
        let mut sent = 0;
        for piece in body[start..end].chunks(64 * 1024) {
            if hangs_up_after > 0 && sent >= hangs_up_after {
                return None;
            }
            output.write_all(piece).ok()?;
            sent += piece.len();
            std::thread::sleep(Duration::from_millis(self.delay.load(Ordering::SeqCst)));
        }
        (!has_no_length).then_some(())
    }
}

struct Bench {
    engine: Engine,
    events: Receiver<Event>,
    dir: PathBuf,
}

impl Bench {
    fn new(name: &str, settings: DownloadSettings) -> Self {
        let dir = std::env::temp_dir().join(format!("zivar-engine-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self::open(dir, settings)
    }

    fn open(dir: PathBuf, settings: DownloadSettings) -> Self {
        let (tell, events) = channel();
        let tell = Mutex::new(tell);
        let engine = Engine::new(dir.join("plans"), &settings, move |event| drop(super::open(&tell).send(event)));
        Self { engine, events, dir }
    }

    fn new_file(&self, url: String) -> New {
        New { url, page: String::new(), name: None, dir: self.dir.clone(), private: false, total: None, resumable: false, video: None, folder: String::new() }
    }

    fn add(&self, id: u32, url: String) {
        self.engine.add(id, self.new_file(url), Login::default(), Begin::Now);
    }

    /// Waits until a download is in this state.
    fn until(&self, id: u32, state: &str) -> Report {
        self.until_that(id, |report| report.state == state)
    }

    fn until_that(&self, id: u32, is_right: impl Fn(&Report) -> bool) -> Report {
        let mut seen = Vec::new();
        loop {
            match self.events.recv_timeout(LONG) {
                Ok(Event::Changed(report)) if report.id == id && is_right(&report) => return *report,
                Ok(event) => seen.push(event),
                Err(_) => panic!("never came: {seen:#?}"),
            }
        }
    }

    fn until_received(&self, id: u32, bytes: u64) -> usize {
        loop {
            match self.events.recv_timeout(LONG).expect("progress") {
                Event::Progress { id: this, received, connections, .. } if this == id && received >= bytes => return connections,
                _ => {}
            }
        }
    }

    fn has_no_leftovers(&self) -> bool {
        let is_left = |path: PathBuf| path.extension().is_some_and(|end| end == "zvpart" || end == "json" || end == sealed::EXTENSION);
        let files = |dir: &Path| std::fs::read_dir(dir).into_iter().flatten().flatten().any(|file| is_left(file.path()));
        !files(&self.dir) && !files(&self.dir.join("plans"))
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        self.engine.rest();
    }
}

fn is_whole(server: &Server, report: &Report) -> bool {
    std::fs::read(&report.path).unwrap() == *open(&server.body)
}

const MB: usize = 1024 * 1024;

#[test]
fn a_file_comes_over_several_connections() {
    let (server, base) = Server::start(9 * MB + 17);
    server.delay.store(15, Ordering::SeqCst);
    *open(&server.disposition) = "attachment; filename=\"Pemasang.exe\"".into();
    let bench = Bench::new("several", DownloadSettings::default());
    let mut new = bench.new_file(format!("{base}/unduh?id=1"));
    new.page = format!("{base}/halaman");
    let login = Login { cookies: "sesi=abc".into(), user_agent: "Uji/1".into() };
    bench.engine.add(1, new, login, Begin::Ask);
    assert_eq!(bench.until(1, downloads::ASKING).filename, "unduh");
    assert!(open(&server.requests).is_empty(), "waits for the answer");
    bench.engine.start(1, "", true);
    assert_eq!(bench.until_received(1, MB as u64), 4);
    let done = bench.until(1, downloads::DONE);
    assert_eq!(done.filename, "Pemasang.exe");
    assert_eq!((done.received, done.total), (9 * MB as u64 + 17, Some(9 * MB as u64 + 17)));
    assert!(is_whole(&server, &done) && bench.has_no_leftovers());
    for request in open(&server.requests).iter() {
        let request = request.to_ascii_lowercase();
        for line in ["cookie: sesi=abc\r\n", "user-agent: uji/1\r\n", "/halaman\r\n", "accept-encoding: identity\r\n"] {
            assert_eq!(request.matches(line).count(), 1, "{line} in {request}");
        }
    }
}

#[test]
fn a_lost_connection_is_no_end() {
    let (server, base) = Server::start(5 * MB);
    server.hangs_up_after.store(700_000, Ordering::SeqCst);
    let bench = Bench::new("lost", DownloadSettings::default());
    bench.add(1, format!("{base}/a.zip"));
    assert!(is_whole(&server, &bench.until(1, downloads::DONE)));
}

#[test]
fn a_server_may_allow_few_connections() {
    let (server, base) = Server::start(6 * MB);
    server.most_connections.store(2, Ordering::SeqCst);
    server.delay.store(5, Ordering::SeqCst);
    let bench = Bench::new("few", DownloadSettings { connections: 8, ..Default::default() });
    bench.add(1, format!("{base}/a.zip"));
    assert!(is_whole(&server, &bench.until(1, downloads::DONE)));
}

#[test]
fn a_pause_keeps_what_is_there_even_after_a_restart() {
    let (server, base) = Server::start(8 * MB);
    server.delay.store(60, Ordering::SeqCst);
    let bench = Bench::new("pause", DownloadSettings::default());
    bench.add(7, format!("{base}/a.zip"));
    bench.until_received(7, 2 * MB as u64);
    let start = Instant::now();
    bench.engine.pause(7);
    let paused = bench.until(7, downloads::PAUSED);
    assert!(start.elapsed() < Duration::from_secs(1), "{:?}", start.elapsed());
    assert!(paused.resumable && paused.received >= 2 * MB as u64);
    let dir = bench.dir.clone();
    drop(bench);

    open(&server.requests).clear();
    let bench = Bench::open(dir, DownloadSettings::default());
    bench.engine.restore(|id| id == 7);
    assert_eq!(bench.until(7, downloads::PAUSED), paused);
    server.delay.store(0, Ordering::SeqCst);
    bench.engine.resume(7, Login::default());
    let done = bench.until(7, downloads::DONE);
    assert!(is_whole(&server, &done) && bench.has_no_leftovers());
    let asked: u64 = open(&server.requests)
        .iter()
        .filter_map(|request| {
            let range = request.split("range: bytes=").nth(1).or(request.split("Range: bytes=").nth(1))?;
            let (start, end) = range.lines().next()?.split_once('-')?;
            Some(end.parse::<u64>().ok()? + 1 - start.parse::<u64>().ok()?)
        })
        .take(5)
        .sum();
    assert!(asked <= 8 * MB as u64 - paused.received + 1, "asked for {asked} bytes again");
}

#[test]
fn a_changed_file_starts_over() {
    let (server, base) = Server::start(6 * MB);
    server.delay.store(60, Ordering::SeqCst);
    let bench = Bench::new("changed", DownloadSettings::default());
    bench.add(1, format!("{base}/a.zip"));
    bench.until_received(1, MB as u64);
    bench.engine.pause(1);
    bench.until(1, downloads::PAUSED);
    open(&server.body).reverse();
    *open(&server.etag) = "\"two\"".into();
    server.delay.store(0, Ordering::SeqCst);
    bench.engine.resume(1, Login::default());
    assert!(is_whole(&server, &bench.until(1, downloads::DONE)));
}

#[test]
fn servers_without_parts_or_length_work_too() {
    let (server, base) = Server::start(3 * MB);
    server.has_no_ranges.store(true, Ordering::SeqCst);
    let bench = Bench::new("plain", DownloadSettings::default());
    bench.add(1, format!("{base}/a.zip"));
    let done = bench.until(1, downloads::DONE);
    assert!(is_whole(&server, &done) && !done.resumable);
    server.has_no_length.store(true, Ordering::SeqCst);
    bench.add(2, format!("{base}/a.zip"));
    let done = bench.until(2, downloads::DONE);
    assert!(is_whole(&server, &done) && done.total.is_none());
    assert_eq!((done.filename.as_str(), done.received), ("a (1).zip", 3 * MB as u64));
    open(&server.body).clear();
    server.has_no_length.store(false, Ordering::SeqCst);
    bench.add(3, format!("{base}/kosong.txt"));
    assert_eq!(bench.until(3, downloads::DONE).total, Some(0));
}

#[test]
fn the_queue_keeps_its_order_and_its_size() {
    let (server, base) = Server::start(2 * MB);
    server.delay.store(30, Ordering::SeqCst);
    let bench = Bench::new("queue", DownloadSettings { at_once: 1, ..Default::default() });
    for id in 1..=4 {
        bench.add(id, format!("{base}/{id}.zip"));
    }
    assert_eq!(bench.engine.queue(), [2, 3, 4]);
    bench.engine.move_in_queue(4, -1);
    bench.engine.move_in_queue(2, i32::MAX);
    assert_eq!(bench.engine.queue(), [4, 3, 2]);
    bench.engine.cancel(3);
    let mut order = Vec::new();
    while order.len() < 4 {
        if let Event::Changed(report) = bench.events.recv_timeout(LONG).unwrap()
            && matches!(report.state, downloads::DONE | downloads::CANCELED)
        {
            order.push(report.id);
        }
    }
    assert_eq!(order, [3, 1, 4, 2]);
    assert!(bench.has_no_leftovers());
}

#[test]
fn a_cancelled_download_leaves_nothing() {
    let (server, base) = Server::start(8 * MB);
    server.delay.store(60, Ordering::SeqCst);
    let bench = Bench::new("cancel", DownloadSettings::default());
    bench.add(1, format!("{base}/a.zip"));
    bench.until_received(1, 1);
    assert_eq!(bench.engine.with_address(&format!("{base}/a.zip")), Some(1));
    bench.engine.cancel(1);
    bench.until(1, downloads::CANCELED);
    assert!(bench.has_no_leftovers() && !bench.engine.has(1));
    assert!(!bench.dir.join("a.zip").exists());
}

#[test]
fn the_speed_limit_counts_for_all_together() {
    let (_server, base) = Server::start(MB);
    let bench = Bench::new("limit", DownloadSettings { speed_limit: 1024, ..Default::default() });
    let start = Instant::now();
    bench.add(1, format!("{base}/a.zip"));
    bench.add(2, format!("{base}/b.zip"));
    bench.until(1, downloads::DONE);
    let time = start.elapsed().as_secs_f64();
    assert!((1.0..4.0).contains(&time), "{time}");
}

#[test]
fn a_dead_link_can_be_replaced() {
    let (server, base) = Server::start(6 * MB);
    server.delay.store(60, Ordering::SeqCst);
    let bench = Bench::new("replace", DownloadSettings::default());
    bench.add(1, format!("{base}/a.zip"));
    bench.until_received(1, MB as u64);
    bench.engine.pause(1);
    bench.until(1, downloads::PAUSED);
    bench.engine.change_address(1, &format!("{base}/gone"), Login::default());
    let failed = bench.until(1, downloads::FAILED);
    assert!(failed.error.contains("no longer there") && failed.received >= MB as u64, "{failed:?}");

    bench.engine.await_link(1, true);
    assert_eq!(bench.engine.awaiting(5), None);
    assert_eq!(bench.engine.awaiting(6 * MB as u64), Some(1));
    // Another server names the same file in its own way.
    *open(&server.etag) = "\"elsewhere\"".into();
    server.delay.store(0, Ordering::SeqCst);
    open(&server.requests).clear();
    bench.engine.change_address(1, &format!("{base}/b.zip"), Login::default());
    let done = bench.until(1, downloads::DONE);
    assert!(is_whole(&server, &done) && done.filename == "a.zip");
    assert!(!open(&server.requests).iter().any(|request| request.contains("bytes=0-1")), "started over");
}

#[test]
fn a_sign_in_page_does_not_replace_the_file() {
    let (server, base) = Server::start(4 * MB);
    // Slow enough that the pause comes before the end on any computer.
    server.delay.store(400, Ordering::SeqCst);
    let bench = Bench::new("sign-in", DownloadSettings::default());
    bench.add(1, format!("{base}/a.zip"));
    bench.until_received(1, 1);
    bench.engine.pause(1);
    let paused = bench.until(1, downloads::PAUSED);
    bench.engine.change_address(1, &format!("{base}/to//sign-in"), Login::default());
    let failed = bench.until(1, downloads::FAILED);
    assert!(failed.error.contains("Sign in") && failed.received == paused.received, "{failed:?}");
}

#[test]
fn another_file_behind_a_new_link_is_refused() {
    let (server, base) = Server::start(4 * MB);
    // Slow enough that the pause comes before the end on any computer.
    server.delay.store(400, Ordering::SeqCst);
    let bench = Bench::new("other", DownloadSettings::default());
    bench.add(1, format!("{base}/a.zip"));
    bench.until_received(1, 1);
    bench.engine.pause(1);
    let paused = bench.until(1, downloads::PAUSED);
    open(&server.body).truncate(3 * MB);
    bench.engine.change_address(1, &format!("{base}/b.zip"), Login::default());
    let failed = bench.until(1, downloads::FAILED);
    assert!(failed.error.contains("another file"), "{failed:?}");
    assert_eq!(failed.received, paused.received);
}

#[test]
fn cookies_stay_with_their_website() {
    let (server, base) = Server::start(10);
    let (other, other_base) = Server::start(10);
    let login = Login { cookies: "sesi=abc; ticket=1".into(), user_agent: String::new() };
    let found = look_up(&agent(SILENCE), &format!("{base}/to//a.zip"), "", &login).unwrap();
    assert_eq!(found.cookies, "sesi=abc; ticket=7");
    let found = look_up(&agent(SILENCE), &format!("{base}/to/{other_base}/a.zip"), "", &login).unwrap();
    assert_eq!((found.cookies.as_str(), found.total), ("", Some(10)));
    assert!(open(&server.requests).iter().all(|request| request.to_ascii_lowercase().matches("cookie:").count() == 1));
    assert!(open(&other.requests).iter().all(|request| !request.to_ascii_lowercase().contains("cookie:")));
}

#[test]
fn private_downloads_are_not_written_down() {
    let (server, base) = Server::start(4 * MB);
    server.delay.store(60, Ordering::SeqCst);
    let bench = Bench::new("private", DownloadSettings { kind_folders: true, ..Default::default() });
    let new = New { private: true, ..bench.new_file(format!("{base}/a.zip")) };
    bench.engine.add(1, new, Login::default(), Begin::Now);
    bench.until_received(1, 1);
    assert!(sealed::read(&bench.dir.join("plans/1.json")).is_none());
    assert!(bench.dir.join("Archives/a.zip.zvpart").exists());
    bench.engine.rest();
    assert!(!bench.dir.join("Archives/a.zip.zvpart").exists());
}

#[test]
fn a_second_zivar_leaves_the_downloads_of_the_first_alone() {
    let (server, base) = Server::start(4 * MB);
    server.delay.store(60, Ordering::SeqCst);
    let first = Bench::new("second", DownloadSettings::default());
    first.add(1, format!("{base}/a.zip"));
    first.until_received(1, 1);
    let second = Bench::open(first.dir.clone(), DownloadSettings::default());
    second.engine.restore(|_| false);
    second.add(1, format!("{base}/a.zip"));
    let done = second.until(1, downloads::DONE);
    assert!(is_whole(&server, &done) && done.filename == "a (1).zip");
    let done = first.until(1, downloads::DONE);
    assert!(is_whole(&server, &done) && done.filename == "a.zip");
}

#[test]
fn checksums_follow_the_length_of_the_expected_one() {
    let bench = Bench::new("sum", DownloadSettings::default());
    let file = bench.dir.join("abc.txt");
    std::fs::write(&file, "abc").unwrap();
    let sum = |like: &str| {
        bench.engine.check_sum(1, file.clone(), like);
        match bench.events.recv_timeout(LONG).unwrap() {
            Event::Sum { result, .. } => result.unwrap(),
            event => panic!("{event:?}"),
        }
    };
    assert_eq!(sum(&"0".repeat(32)), ("MD5", "900150983cd24fb0d6963f7d28e17f72".into()));
    assert_eq!(sum(&"0".repeat(40)), ("SHA-1", "a9993e364706816aba3e25717850c26c9cd0d89d".into()));
    let (method, value) = sum("");
    assert_eq!((method, &value[..16]), ("SHA-256", "ba7816bf8f01cfea"));
}

#[test]
fn ranges_in_links_are_spelled_out() {
    let links = |text| read_links(text, 1000);
    assert_eq!(links("https://a.test/[08-10].zip").unwrap(), ["https://a.test/08.zip", "https://a.test/09.zip", "https://a.test/10.zip"]);
    assert_eq!(links("https://a.test/[a-b][1-2]").unwrap().len(), 4);
    assert_eq!(links("https://a.test/x\nhttps://a.test/x  http://b.test").unwrap(), ["https://a.test/x", "http://b.test/"]);
    assert_eq!(links("http://[::1]/a[b].zip").unwrap().len(), 1);
    for wrong in ["", "halo", "file:///etc/passwd", "https://a.test/[1-5000]", "https://a.test/[5-1]", "https://a.test/[1-100][1-100]"] {
        assert!(links(wrong).is_err(), "{wrong}");
    }
}

#[test]
fn an_idle_connection_takes_over_half_of_the_largest_part() {
    let mb = MB as u64;
    let plan = Plan { parts: divide(Some(8 * mb), 1), ..Plan::default() };
    let run = Run::new(&plan);
    assert_eq!(run.take_part(true), Some(0));
    assert_eq!(run.take_part(false), None);
    assert_eq!(run.take_part(true), Some(1));
    let ends: Vec<_> = open(&run.parts).iter().map(|part| (part.next, part.end)).collect();
    assert_eq!(ends, [(0, 4 * mb), (4 * mb, 8 * mb)]);
    assert_eq!(divide(Some(100), 4).len(), 1);
    assert_eq!(divide(Some(3 * mb), 4).len(), 3);
}

#[test]
fn a_schedule_makes_downloads_wait() {
    let (server, base) = Server::start(6 * MB);
    server.delay.store(40, Ordering::SeqCst);
    let bench = Bench::new("schedule", DownloadSettings::default());
    bench.add(1, format!("{base}/a.zip"));
    bench.until_received(1, MB as u64);
    bench.engine.set_open(false);
    let waiting = bench.until(1, downloads::QUEUED);
    assert!(waiting.received >= MB as u64);
    bench.add(2, format!("{base}/b.zip"));
    bench.add(3, format!("{base}/c.zip"));
    server.delay.store(0, Ordering::SeqCst);
    bench.engine.start_anyway(3);
    assert!(is_whole(&server, &bench.until(3, downloads::DONE)));
    assert_eq!(bench.engine.queue(), [1, 2]);
    open(&server.requests).clear();
    bench.engine.set_open(true);
    assert!(is_whole(&server, &bench.until(1, downloads::DONE)));
    let starts: Vec<_> = open(&server.requests).iter().filter(|request| request.contains("/a.zip")).filter(|request| request.contains("bytes=0-") && !request.contains("bytes=0-0\r")).cloned().collect();
    assert!(starts.is_empty(), "goes on where it stopped: {starts:?}");
}

/// Two ways to this computer, which the server can tell apart by where they come from.
#[cfg(target_os = "linux")]
fn two_networks(_: &DownloadSettings, _: &str) -> Vec<Network> {
    let network = |name: &str, last| Network { name: name.into(), kind: "other", is_virtual: false, address: [127, 0, 0, last].into(), index: 0 };
    vec![network("Wi-Fi", 2), network("Ponsel", 3), network("Mati", 4)]
}

#[cfg(target_os = "linux")]
#[test]
fn a_file_comes_through_all_networks_that_work() {
    let (server, base) = Server::start(12 * MB);
    server.delay.store(20, Ordering::SeqCst);
    open(&server.blocked).push("127.0.0.4".into());
    let bench = Bench::new("networks", DownloadSettings { connections: 2, ..Default::default() });
    *open(&bench.engine.0.networks) = two_networks;
    bench.add(1, format!("{base}/a.zip"));
    assert_eq!(bench.until_received(1, MB as u64), 4);
    assert!(["127.0.0.2", "127.0.0.3"].iter().all(|from| open(&server.origins).contains(*from)));
    // One of them goes away in the middle.
    open(&server.blocked).push("127.0.0.3".into());
    server.hangs_up_after.store(300_000, Ordering::SeqCst);
    assert!(is_whole(&server, &bench.until(1, downloads::DONE)));
}
