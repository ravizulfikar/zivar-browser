//! The network and file side of the API client panel. What the panel looks like, and what its
//! collections contain, is up to `ui/api_client.js`; here they are only stored.

use crate::api_connect::{self, Stop};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use ureq::http;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

/// More than this is not read, so a wrong address cannot fill the memory.
const MAX_BODY: usize = 50 * 1024 * 1024;
/// More than this is not shown. The whole answer can still be saved as a file.
const MAX_SHOWN: usize = 2 * 1024 * 1024;

const STORE_FILE: &str = "api-client.json";

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Command {
    Load,
    Save { store: Value },
    Send { tab: u32, run: u32, request: Request },
    /// Stops the request of a tab, or forgets the answer that it kept.
    Drop { tab: u32 },
    SaveBody { tab: u32, name: String },
    Export { name: String, text: String },
    PickFile { target: String },
    ClearCookies,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Request {
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    body: Body,
    /// Zero waits as long as it takes.
    #[serde(default)]
    timeout_ms: u64,
    #[serde(default = "yes")]
    follow_redirects: bool,
    #[serde(default = "yes")]
    verify_certificates: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Body {
    None,
    Text { text: String },
    File { path: String },
    Multipart { parts: Vec<Part> },
}

#[derive(Debug, Clone, Deserialize)]
struct Part {
    name: String,
    #[serde(default)]
    value: String,
    /// Sends this file instead of `value`.
    #[serde(default)]
    path: Option<String>,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Shown {
    Text { text: String },
    Image { mime: String, data: String },
    Binary,
}

/// What a tab last sent. The bytes stay here so that they can be saved as they came.
#[derive(Default)]
struct Kept {
    run: u32,
    bytes: Vec<u8>,
    stop: Stop,
}

pub struct ApiClient {
    agent: ureq::Agent,
    kept: Arc<Mutex<HashMap<u32, Kept>>>,
    dir: PathBuf,
}

impl ApiClient {
    pub fn new(dir: PathBuf) -> Self {
        let config = ureq::config::Config::builder()
            .http_status_as_error(false)
            .allow_non_standard_methods(true)
            .user_agent(concat!("Zivar/", env!("CARGO_PKG_VERSION")))
            .tls_config(tls(true))
            .build();
        Self { agent: api_connect::agent(config), kept: Arc::default(), dir }
    }

    /// Carries out a command that needs no window. `reply` gets a message for the panel, and may
    /// be called later from another thread.
    pub fn handle(&self, command: Command, reply: impl Fn(Value) + Send + 'static) {
        match command {
            Command::Load => reply(json!({ "type": "store", "store": self.load() })),
            Command::Save { store } => {
                if let Err(err) = self.save(&store) {
                    reply(json!({ "type": "save_failed", "error": err.to_string() }));
                }
            }
            Command::Send { tab, run, request } => {
                let stop = Stop::default();
                if let Ok(mut kept) = self.kept.lock()
                    && let Some(earlier) = kept.insert(tab, Kept { run, bytes: Vec::new(), stop: stop.clone() })
                {
                    earlier.stop.stop();
                }
                let agent = self.agent.clone();
                let kept = Arc::clone(&self.kept);
                std::thread::spawn(move || {
                    let (mut answer, bytes) = send(&agent, &request, &stop);
                    if let Ok(mut kept) = kept.lock()
                        && let Some(entry) = kept.get_mut(&tab)
                        && entry.run == run
                    {
                        entry.bytes = bytes;
                        answer["type"] = json!("response");
                        answer["tab"] = json!(tab);
                        answer["run"] = json!(run);
                        reply(answer);
                    }
                });
            }
            Command::Drop { tab } => {
                if let Ok(mut kept) = self.kept.lock()
                    && let Some(entry) = kept.remove(&tab)
                {
                    entry.stop.stop();
                }
            }
            Command::SaveBody { tab, name } => {
                let saved = match self.kept.lock() {
                    Ok(kept) => match kept.get(&tab) {
                        Some(entry) => save_download(&name, &entry.bytes),
                        None => Err(std::io::Error::other("send the request again first")),
                    },
                    Err(_) => return,
                };
                reply(saved_message(saved));
            }
            Command::Export { name, text } => {
                reply(saved_message(save_download(&name, text.as_bytes())));
            }
            Command::ClearCookies => {
                self.agent.cookie_jar_lock().clear();
                reply(json!({ "type": "notice", "text": "Cookies cleared" }));
            }
            Command::PickFile { .. } => {}
        }
    }

    fn load(&self) -> Value {
        let path = self.dir.join(STORE_FILE);
        let Ok(text) = fs::read_to_string(&path) else { return Value::Null };
        serde_json::from_str(&text).unwrap_or_else(|_| {
            // The next save would replace it, and a person may still be able to repair it.
            let _ = fs::rename(&path, path.with_extension("damaged.json"));
            Value::Null
        })
    }

    fn save(&self, store: &Value) -> std::io::Result<()> {
        let path = self.dir.join(STORE_FILE);
        // Writing beside the file first keeps the old data if the computer stops halfway.
        let unfinished = path.with_extension("json.tmp");
        fs::write(&unfinished, serde_json::to_string(store)?)?;
        fs::rename(&unfinished, &path)
    }
}

fn save_download(name: &str, bytes: &[u8]) -> std::io::Result<String> {
    let name: String = name
        .chars()
        .map(|c| if c.is_control() || r#"\/:*?"<>|"#.contains(c) { '_' } else { c })
        .take(100)
        .collect();
    let dir = crate::storage::downloads_dir();
    let path = crate::downloads::unique_path(&dir, name.trim(), &Default::default());
    fs::write(&path, bytes)?;
    Ok(path.file_name().unwrap_or_default().to_string_lossy().into_owned())
}

fn saved_message(saved: std::io::Result<String>) -> Value {
    let text = match saved {
        Ok(name) => format!("Saved {name} in Downloads"),
        Err(err) => format!("Could not save the file: {err}"),
    };
    json!({ "type": "notice", "text": text })
}

/// Uses the certificates that the system trusts, so local ones such as those of Laragon work.
fn tls(verify: bool) -> TlsConfig {
    TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .disable_verification(!verify)
        .build()
}

/// The answer for the panel, and the body as it came.
fn send(agent: &ureq::Agent, request: &Request, stop: &Stop) -> (Value, Vec<u8>) {
    let start = Instant::now();
    match stop.during(|| try_send(agent, request, start, stop)) {
        Ok(done) => done,
        Err(error) => {
            (json!({ "error": error, "totalMs": start.elapsed().as_millis() as u64 }), Vec::new())
        }
    }
}

fn try_send(
    agent: &ureq::Agent,
    request: &Request,
    start: Instant,
    stop: &Stop,
) -> Result<(Value, Vec<u8>), String> {
    let mut builder = http::Request::builder().method(request.method.as_str()).uri(&request.url);
    for (name, value) in &request.headers {
        let value = http::HeaderValue::from_bytes(value.as_bytes())
            .map_err(|_| format!("The value of the header \"{name}\" has a character that is not allowed."))?;
        builder = builder.header(name, value);
    }
    let has = |wanted: &str| request.headers.iter().any(|(name, _)| name.eq_ignore_ascii_case(wanted));
    let (body, length, content_type) = request.body.open()?;
    if let Some(length) = length
        && !has("content-length")
        && !has("transfer-encoding")
    {
        builder = builder.header("content-length", length);
    }
    if let Some(content_type) = content_type
        && !has("content-type")
    {
        builder = builder.header("content-type", content_type);
    }
    let http_request = builder.body(body).map_err(|err| describe(&err.into(), request))?;
    let http_request = agent
        .configure_request(http_request)
        .timeout_global((request.timeout_ms > 0).then(|| Duration::from_millis(request.timeout_ms)))
        .max_redirects(if request.follow_redirects { 10 } else { 0 })
        .tls_config(tls(request.verify_certificates))
        .build();

    let response = agent.run(http_request).map_err(|err| describe(&err, request))?;
    let wait_ms = start.elapsed().as_millis() as u64;
    let status = response.status();
    let version = format!("{:?}", response.version());
    let final_url = {
        use ureq::ResponseExt;
        response.get_uri().to_string()
    };
    let headers: Vec<(String, String)> = response
        .headers()
        .iter()
        .map(|(name, value)| (name.to_string(), String::from_utf8_lossy(value.as_bytes()).into_owned()))
        .collect();
    let content_type = headers
        .iter()
        .find(|(name, _)| name == "content-type")
        .map(|(_, value)| value.to_ascii_lowercase())
        .unwrap_or_default();

    let mut bytes = Vec::new();
    let mut reader = response.into_body().into_with_config().limit(u64::MAX).reader();
    let mut chunk = [0u8; 16 * 1024];
    let mut cut_off = false;
    let mut broke_off = None;
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => bytes.extend_from_slice(&chunk[..read]),
            // The part that did arrive often tells what went wrong.
            Err(err) => {
                broke_off = Some(err.to_string());
                break;
            }
        }
        if bytes.len() > MAX_BODY {
            bytes.truncate(MAX_BODY);
            cut_off = true;
            break;
        }
        if stop.is_stopped() {
            return Err("Canceled".to_string());
        }
    }
    let shown = show(&bytes, &content_type);
    let is_short = matches!(shown, Shown::Text { .. }) && bytes.len() > MAX_SHOWN;
    let answer = json!({
        "status": status.as_u16(),
        "statusText": status.canonical_reason().unwrap_or(""),
        "version": version,
        "url": final_url,
        "headers": headers,
        "body": shown,
        "size": bytes.len(),
        "shownPart": is_short,
        "cutOff": cut_off,
        "brokeOff": broke_off,
        "waitMs": wait_ms,
        "totalMs": start.elapsed().as_millis() as u64,
    });
    Ok((answer, bytes))
}

impl Body {
    /// Something to read the body from, its length, and the content type if it has its own.
    #[allow(clippy::type_complexity)]
    fn open(&self) -> Result<(ureq::SendBody<'static>, Option<u64>, Option<String>), String> {
        match self {
            Body::None => Ok((ureq::SendBody::none(), None, None)),
            Body::Text { text } => {
                let bytes = text.clone().into_bytes();
                let length = bytes.len() as u64;
                Ok((ureq::SendBody::from_owned_reader(Cursor::new(bytes)), Some(length), None))
            }
            Body::File { path } => {
                let (file, length) = open_file(path)?;
                Ok((ureq::SendBody::from_owned_reader(file), Some(length), None))
            }
            Body::Multipart { parts } => {
                let boundary = format!("----zivar{:016x}", random());
                let mut reader: Box<dyn Read> = Box::new(std::io::empty());
                let mut length = 0u64;
                for part in parts {
                    let mut head = format!(
                        "--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"",
                        quoted(&part.name)
                    );
                    let (content, size): (Box<dyn Read>, u64) = match &part.path {
                        Some(path) => {
                            let (file, size) = open_file(path)?;
                            let name = Path::new(path).file_name().unwrap_or_default().to_string_lossy();
                            head += &format!(
                                "; filename=\"{}\"\r\nContent-Type: {}",
                                quoted(&name),
                                mime_of(path)
                            );
                            (Box::new(file), size)
                        }
                        None => (
                            Box::new(Cursor::new(part.value.clone().into_bytes())),
                            part.value.len() as u64,
                        ),
                    };
                    head += "\r\n\r\n";
                    length += head.len() as u64 + size + 2;
                    reader = Box::new(
                        reader.chain(Cursor::new(head.into_bytes())).chain(content).chain(&b"\r\n"[..]),
                    );
                }
                let end = format!("--{boundary}--\r\n");
                length += end.len() as u64;
                reader = Box::new(reader.chain(Cursor::new(end.into_bytes())));
                Ok((
                    ureq::SendBody::from_owned_reader(reader),
                    Some(length),
                    Some(format!("multipart/form-data; boundary={boundary}")),
                ))
            }
        }
    }
}

fn open_file(path: &str) -> Result<(fs::File, u64), String> {
    if path.is_empty() {
        return Err("Choose the file to send first.".to_string());
    }
    let open = || {
        let file = fs::File::open(path)?;
        let about = file.metadata()?;
        if about.is_dir() {
            return Err(std::io::Error::other("it is a folder"));
        }
        Ok((file, about.len()))
    };
    open().map_err(|err: std::io::Error| format!("Could not read {path}: {err}"))
}

/// A number that no one has to guess right; it only keeps a boundary out of the content.
fn random() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::hash_map::RandomState::new().build_hasher().finish()
}

/// Escapes a form field name the way browsers do.
fn quoted(name: &str) -> String {
    name.replace('"', "%22").replace('\r', "%0D").replace('\n', "%0A")
}

fn mime_of(path: &str) -> &'static str {
    let extension = Path::new(path).extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "json" => "application/json",
        "xml" => "application/xml",
        "csv" => "text/csv",
        "txt" | "log" | "md" => "text/plain",
        "html" | "htm" => "text/html",
        "zip" => "application/zip",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "mp4" => "video/mp4",
        "mp3" => "audio/mpeg",
        _ => "application/octet-stream",
    }
}

fn show(bytes: &[u8], content_type: &str) -> Shown {
    let mime = content_type.split(';').next().unwrap_or("").trim();
    if mime.starts_with("image/") && mime != "image/svg+xml" && bytes.len() <= MAX_SHOWN * 4 {
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        return Shown::Image { mime: mime.to_string(), data };
    }
    let part = &bytes[..bytes.len().min(MAX_SHOWN)];
    if content_type.contains("charset=iso-8859-1") || content_type.contains("charset=windows-1252") {
        return Shown::Text { text: part.iter().map(|&b| b as char).collect() };
    }
    let is_named_text = mime.starts_with("text/")
        || ["json", "xml", "javascript", "yaml", "x-www-form-urlencoded"].iter().any(|t| mime.contains(t));
    // The limit can fall in the middle of a character, which is not a sign of binary data.
    let is_text = match std::str::from_utf8(part) {
        Ok(_) => true,
        Err(err) => err.error_len().is_none() && bytes.len() > MAX_SHOWN,
    };
    if is_named_text || (is_text && !part.contains(&0)) {
        Shown::Text { text: String::from_utf8_lossy(part).into_owned() }
    } else {
        Shown::Binary
    }
}

/// Says what went wrong, and what to do about it where that is known.
fn describe(err: &ureq::Error, request: &Request) -> String {
    use std::io::ErrorKind;
    let host = request.url.parse::<http::Uri>().ok().and_then(|uri| uri.authority().map(|a| a.to_string()));
    let host = host.as_deref().unwrap_or("the server");
    match err {
        ureq::Error::HostNotFound => format!("No server found at {host}. Check the address."),
        ureq::Error::Timeout(_) => format!(
            "{host} did not finish within {} s. The time limit is in the Settings of this request.",
            request.timeout_ms as f64 / 1000.0
        ),
        ureq::Error::Io(io) => match io.kind() {
            ErrorKind::ConnectionRefused => format!("{host} refused the connection. Is the server running?"),
            ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted | ErrorKind::UnexpectedEof => {
                format!("{host} closed the connection before it answered.")
            }
            _ => format!("Could not reach {host}: {io}"),
        },
        ureq::Error::NativeTls(tls) => format!(
            "No secure connection with {host}: {tls}. For a server of your own, you can turn off \
             \"Check certificates\" in the Settings of this request."
        ),
        ureq::Error::BadUri(_) | ureq::Error::Http(_) => format!("This request is not valid: {err}"),
        ureq::Error::TooManyRedirects => format!("{host} kept redirecting. Turn off \"Follow redirects\" to see where to."),
        ureq::Error::RedirectFailed => format!(
            "{host} redirects this request, but its body cannot be sent twice. Turn off \"Follow \
             redirects\" to see the new address, and send it there."
        ),
        _ => err.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;
    use std::sync::mpsc;

    /// Answers one connection after another with these, and passes on what was asked.
    fn server(answers: Vec<Vec<u8>>) -> (String, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let (tell, asked) = mpsc::channel();
        std::thread::spawn(move || {
            for answer in answers {
                let (mut stream, _) = listener.accept().unwrap();
                let mut seen = Vec::new();
                let mut chunk = [0u8; 4096];
                loop {
                    let text = String::from_utf8_lossy(&seen).into_owned();
                    if let Some((head, body)) = text.split_once("\r\n\r\n") {
                        let length = head
                            .lines()
                            .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length: ")?.parse().ok())
                            .unwrap_or(0usize);
                        if body.len() >= length {
                            break;
                        }
                    }
                    match stream.read(&mut chunk).unwrap() {
                        0 => break,
                        read => seen.extend_from_slice(&chunk[..read]),
                    }
                }
                tell.send(String::from_utf8_lossy(&seen).into_owned()).unwrap();
                stream.write_all(&answer).unwrap();
            }
        });
        (address, asked)
    }

    fn ok(content_type: &str, body: &[u8]) -> Vec<u8> {
        let mut answer = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        answer.extend_from_slice(body);
        answer
    }

    fn request(value: Value) -> Request {
        serde_json::from_value(value).unwrap()
    }

    fn client(name: &str) -> ApiClient {
        let dir = std::env::temp_dir().join(format!("zivar-api-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        ApiClient::new(dir)
    }

    #[test]
    fn any_method_can_have_a_body() {
        for method in ["POST", "DELETE", "GET", "PURGE"] {
            let (url, asked) = server(vec![ok("application/json", b"{\"a\":1}")]);
            let (answer, bytes) = send(
                &client("method").agent,
                &request(json!({
                    "method": method, "url": url, "headers": [["X-Test", "ya"]],
                    "body": { "kind": "text", "text": "halo" },
                })),
                &Stop::default(),
            );
            assert_eq!(answer["status"], 200, "{method}: {answer}");
            assert_eq!(answer["body"], json!({ "kind": "text", "text": "{\"a\":1}" }));
            assert_eq!(bytes, b"{\"a\":1}");
            let asked = asked.recv().unwrap();
            assert!(asked.starts_with(&format!("{method} / HTTP/1.1\r\n")), "{asked}");
            assert!(asked.contains("x-test: ya\r\n") && asked.ends_with("\r\n\r\nhalo"), "{asked}");
        }
    }

    #[test]
    fn forms_can_send_files() {
        let client = client("form");
        let file = client.dir.join("foto \"a\".png");
        #[cfg(target_os = "windows")]
        let file = file.with_file_name("foto.png");
        fs::write(&file, "ISI").unwrap();
        let (url, asked) = server(vec![ok("text/plain", b"ok")]);
        let (answer, _) = send(
            &client.agent,
            &request(json!({
                "method": "POST", "url": url, "headers": [],
                "body": { "kind": "multipart", "parts": [
                    { "name": "nama", "value": "Budi é" },
                    { "name": "berkas", "path": file },
                ] },
            })),
            &Stop::default(),
        );
        assert_eq!(answer["status"], 200, "{answer}");
        let asked = asked.recv().unwrap();
        assert!(asked.contains("content-type: multipart/form-data; boundary="), "{asked}");
        assert!(asked.contains("name=\"nama\"\r\n\r\nBudi é\r\n--"), "{asked}");
        assert!(asked.contains("Content-Type: image/png\r\n\r\nISI\r\n--"), "{asked}");
        // The server stops at the announced length, so a wrong one would cut the end off.
        assert!(asked.ends_with("--\r\n"), "{asked}");
    }

    #[test]
    fn redirects_can_be_turned_off() {
        let moved = b"HTTP/1.1 302 Found\r\nlocation: /baru\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
        for follow in [true, false] {
            let (url, _asked) = server(vec![moved.to_vec(), ok("text/plain", b"sampai")]);
            let (answer, _) = send(
                &client("redirect").agent,
                &request(json!({
                    "method": "GET", "url": url, "headers": [], "body": { "kind": "none" },
                    "follow_redirects": follow,
                })),
                &Stop::default(),
            );
            assert_eq!(answer["status"], if follow { 200 } else { 302 }, "{answer}");
            assert_eq!(answer["url"].as_str().unwrap().ends_with("/baru"), follow, "{answer}");
        }
    }

    #[test]
    fn cookies_last_until_they_are_cleared() {
        let login = b"HTTP/1.1 200 OK\r\nset-cookie: sesi=abc; Path=/\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
        let (url, asked) = server(vec![login.to_vec(), ok("text/plain", b""), ok("text/plain", b"")]);
        let client = client("cookies");
        let get = request(json!({ "method": "GET", "url": url, "headers": [], "body": { "kind": "none" } }));
        send(&client.agent, &get, &Stop::default());
        send(&client.agent, &get, &Stop::default());
        client.handle(Command::ClearCookies, |_| {});
        send(&client.agent, &get, &Stop::default());
        let has_cookie: Vec<bool> = asked.iter().take(3).map(|a| a.contains("cookie: sesi=abc")).collect();
        assert_eq!(has_cookie, [false, true, false]);
    }

    #[test]
    fn a_stopped_request_answers_nothing() {
        let client = client("stop");
        let (url, asked) = server(vec![ok("text/plain", b"lama"), ok("text/plain", b"baru")]);
        let get = |run| Command::Send {
            tab: 1,
            run,
            request: request(json!({ "method": "GET", "url": url, "headers": [], "body": { "kind": "none" } })),
        };
        let (tell, answers) = mpsc::channel();
        let first = tell.clone();
        client.handle(get(1), move |answer| first.send(answer).unwrap());
        client.handle(Command::Drop { tab: 1 }, |_| {});
        asked.recv().unwrap();
        client.handle(get(2), move |answer| tell.send(answer).unwrap());
        let answer = answers.recv().unwrap();
        assert_eq!(answer["run"], 2);
        assert_eq!(answer["body"]["text"], "baru");
        assert!(answers.recv().is_err());
    }

    #[test]
    fn stopping_hangs_up_on_a_silent_server() {
        use std::net::TcpStream;
        let client = client("silent");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let get = |run| Command::Send {
            tab: 1,
            run,
            request: request(json!({ "method": "GET", "url": url, "headers": [], "body": { "kind": "none" } })),
        };
        let hear = |stream: &mut TcpStream| {
            stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            stream.read(&mut [0u8; 4096])
        };
        let (tell, answers) = mpsc::channel();
        let tell_first = tell.clone();
        client.handle(get(1), move |answer| tell_first.send(answer).unwrap());
        let (mut stream, _) = listener.accept().unwrap();
        assert!(hear(&mut stream).unwrap() > 0);
        stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n").unwrap();
        assert_eq!(answers.recv().unwrap()["status"], 200);
        // The second request goes over the connection that is still open, and gets no answer.
        client.handle(get(2), move |answer| tell.send(answer).unwrap());
        assert!(hear(&mut stream).unwrap() > 0);
        client.handle(Command::Drop { tab: 1 }, |_| {});
        assert_eq!(hear(&mut stream).unwrap(), 0);
        // The request itself ends too, although the server keeps its side open.
        assert_eq!(answers.recv_timeout(Duration::from_secs(5)), Err(mpsc::RecvTimeoutError::Disconnected));
    }

    #[test]
    fn problems_are_explained() {
        let closed = {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap()
        };
        let try_url = |url: String| {
            let ask = json!({ "method": "GET", "url": url, "headers": [], "body": { "kind": "none" }, "timeout_ms": 20000 });
            send(&client("problem").agent, &request(ask), &Stop::default()).0["error"].as_str().unwrap().to_string()
        };
        let refused = try_url(format!("http://{closed}/"));
        assert!(refused.contains("Is the server running?"), "{refused}");
        let invalid = try_url("http://".to_string());
        assert!(invalid.contains("not valid"), "{invalid}");
    }

    #[test]
    fn only_text_and_pictures_are_shown() {
        assert_eq!(show(b"halo", ""), Shown::Text { text: "halo".into() });
        assert_eq!(show(b"a\0b", ""), Shown::Binary);
        assert_eq!(show(&[0xE9], "text/plain; charset=iso-8859-1"), Shown::Text { text: "é".into() });
        assert!(matches!(show(&[0x89, 0x50], "image/png"), Shown::Image { .. }));
        let long = "é".repeat(MAX_SHOWN);
        assert!(matches!(show(&long.as_bytes()[1..], "text/plain"), Shown::Text { .. }));
        let mut odd = b"a".to_vec();
        odd.extend_from_slice(long.as_bytes());
        assert!(matches!(show(&odd, ""), Shown::Text { .. }));
    }

    #[test]
    fn damaged_collections_are_kept_aside() {
        let client = client("store");
        assert_eq!(client.load(), Value::Null);
        client.save(&json!({ "version": 1 })).unwrap();
        assert_eq!(client.load(), json!({ "version": 1 }));
        fs::write(client.dir.join(STORE_FILE), "{ rusak").unwrap();
        assert_eq!(client.load(), Value::Null);
        assert_eq!(fs::read_to_string(client.dir.join("api-client.damaged.json")).unwrap(), "{ rusak");
    }
}
