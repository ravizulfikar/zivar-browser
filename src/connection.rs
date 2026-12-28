//! The DNS server and the proxy that Zivar uses when the person does not want those of the system.
//!
//! WebView2 has no interface for either. It takes the proxy from its command line, and the DNS
//! server from "Local State", the file with the settings that all of its profiles share. Both
//! count from the moment that the engine starts, so a change waits until Zivar starts again.
//!
//! Zivar's own connections, such as those of the API client, go the same way through `addresses`
//! and `greet`.

use std::io::{self, ErrorKind, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// Only WebView2 lets Zivar choose both.
pub const SUPPORTED: bool = cfg!(target_os = "windows");

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Connection {
    /// Addresses of one DNS-over-HTTPS service, separated by spaces. Empty follows the system.
    pub dns: String,
    pub proxy: ProxyMode,
    /// Stays filled in while another mode is chosen.
    pub proxy_server: ProxyServer,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProxyMode {
    #[default]
    System,
    /// Connects without a proxy, also when the system has one.
    Direct,
    Server,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProxyServer {
    pub kind: ProxyKind,
    /// Host and port.
    pub address: String,
    /// Addresses that are reached without the proxy, separated by semicolons.
    pub bypass: String,
    pub username: String,
    /// Encrypted by `protect`.
    pub password: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProxyKind {
    #[default]
    Http,
    /// WebView2 cannot sign in to these.
    Socks5,
}

/// DNS services by the addresses that people know them by. Zivar reaches them by number, so
/// that not even their name is looked up with the DNS server of the system.
const SERVICES: [(&[&str], &str); 4] = [
    (&["1.1.1.1", "1.0.0.1", "one.one.one.one", "cloudflare-dns.com"], "https://1.1.1.1/dns-query https://1.0.0.1/dns-query"),
    (&["8.8.8.8", "8.8.4.4", "dns.google"], "https://8.8.8.8/dns-query https://8.8.4.4/dns-query"),
    (&["9.9.9.9", "149.112.112.112", "dns.quad9.net"], "https://9.9.9.9/dns-query https://149.112.112.112/dns-query"),
    (&["94.140.14.14", "94.140.15.15", "dns.adguard-dns.com"], "https://94.140.14.14/dns-query https://94.140.15.15/dns-query"),
];

/// Whether this is one of the services that Zivar offers, which need no check.
pub fn is_known_service(dns: &str) -> bool {
    dns.is_empty() || SERVICES.iter().any(|(_, addresses)| *addresses == dns)
}

/// Reads what a person typed as a DNS server: an address such as 1.1.1.1, a name, or a link.
pub fn read_dns(typed: &str) -> Result<String, String> {
    let typed = typed.trim();
    if is_known_service(typed) {
        return Ok(typed.to_string());
    }
    if let Some((_, addresses)) = SERVICES.iter().find(|(names, _)| names.contains(&typed.to_ascii_lowercase().as_str())) {
        return Ok(addresses.to_string());
    }
    // Some services write their address as a template. Without this end it stands for the same.
    let typed = typed.trim_end_matches("{?dns}");
    let link = match typed.parse::<IpAddr>() {
        Ok(IpAddr::V6(ip)) => format!("https://[{ip}]"),
        _ if typed.contains("://") => typed.to_string(),
        _ => format!("https://{typed}"),
    };
    let unclear = || "Enter an address such as 1.1.1.1 or https://dns.example.com/dns-query.".to_string();
    let mut link = url::Url::parse(&link).map_err(|_| unclear())?;
    if link.scheme() != "https" {
        return Err("The address of a DNS server has to start with https://.".into());
    }
    let is_odd = typed.contains(|c: char| c.is_whitespace() || matches!(c, '{' | '}'));
    if is_odd || !link.username().is_empty() || link.password().is_some() {
        return Err(unclear());
    }
    link.set_fragment(None);
    if link.path() == "/" {
        link.set_path("/dns-query");
    }
    Ok(link.to_string())
}

/// Reads what a person typed as the address of a proxy, and returns it as host and port.
pub fn read_proxy_address(typed: &str) -> Result<String, String> {
    let typed = typed.trim();
    let unclear = || "Enter the address and port of the proxy, such as proxy.example.com:8080.".to_string();
    let rest = typed.split_once("://").map_or(typed, |(_, rest)| rest).trim_end_matches('/');
    let link = url::Url::parse(&format!("http://{rest}")).map_err(|_| unclear())?;
    if !link.username().is_empty() || link.password().is_some() {
        return Err("Enter the username and password in their own fields.".into());
    }
    // The link leaves out 80, because that is the usual port of its scheme.
    let port = link.port().or_else(|| rest.ends_with(":80").then_some(80)).filter(|port| *port != 0);
    // The address ends up on a command line, where a quote would start something else.
    let is_fine = |host: &&str| host.chars().all(|c| c.is_ascii_alphanumeric() || ".-_:[]".contains(c));
    match (link.host_str().filter(is_fine), port, link.path(), link.query(), link.fragment()) {
        (Some(host), Some(port), "/", None, None) => Ok(format!("{host}:{port}")),
        _ => Err(unclear()),
    }
}

/// Reads the list of addresses that skip the proxy.
pub fn read_bypass(typed: &str) -> Result<String, String> {
    let entries: Vec<String> = typed
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | ';'))
        .filter(|entry| !entry.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    // These end up on a command line, where a quote or a space would start something else.
    let is_fine = |entry: &String| entry.chars().all(|c| c.is_ascii_alphanumeric() || ".*-_:/[]".contains(c));
    match entries.iter().find(|entry| !is_fine(entry)) {
        Some(entry) => Err(format!("Zivar cannot use “{entry}”. Enter websites such as *.example.com or 192.168.0.0/16.")),
        None => Ok(entries.join(";")),
    }
}

impl Connection {
    /// The arguments that bring the proxy to WebView2, with a space before each.
    pub fn browser_args(&self) -> String {
        match self.proxy {
            ProxyMode::System => String::new(),
            ProxyMode::Direct => " --no-proxy-server".into(),
            ProxyMode::Server => {
                let kind = match self.proxy_server.kind {
                    ProxyKind::Http => "http",
                    ProxyKind::Socks5 => "socks5",
                };
                let mut args = format!(" --proxy-server={kind}://{}", self.proxy_server.address);
                if !self.proxy_server.bypass.is_empty() {
                    args.push_str(" --proxy-bypass-list=");
                    args.push_str(&self.proxy_server.bypass);
                }
                args
            }
        }
    }

    /// Whether the engine has to start again to go from one to the other.
    fn differs_for_engine(&self, other: &Self) -> bool {
        self.dns != other.dns || self.browser_args() != other.browser_args()
    }

    /// Whether this only counts after a restart, as `in_use` never changes.
    pub fn needs_restart(&self, used: &Self) -> bool {
        let login = |c: &Self| (c.proxy_server.username.clone(), c.proxy_server.password.clone());
        self.differs_for_engine(used) || self.proxy == ProxyMode::Server && login(self) != login(used)
    }

    fn follows_system(&self) -> bool {
        self.dns.is_empty() && self.proxy == ProxyMode::System
    }

    /// The proxy for a host, or `None` when Zivar connects to it directly.
    fn proxy_for(&self, host: &str) -> Option<&ProxyServer> {
        (self.proxy == ProxyMode::Server && !skips_proxy(host, &self.proxy_server.bypass)).then_some(&self.proxy_server)
    }
}

/// Decides like Chromium does, which never uses a proxy for this computer.
fn skips_proxy(host: &str, bypass: &str) -> bool {
    let host = host.trim_matches(['[', ']']).trim_end_matches('.').to_ascii_lowercase();
    let ip = host.parse::<IpAddr>().ok();
    if host == "localhost" || host.ends_with(".localhost") || ip.is_some_and(|ip| ip.is_loopback()) {
        return true;
    }
    bypass.split(';').filter(|entry| !entry.is_empty()).any(|entry| {
        if let Some((network, length)) = entry.split_once('/') {
            let network = network.trim_matches(['[', ']']).parse();
            return match (ip, network, length.parse()) {
                (Some(ip), Ok(network), Ok(length)) => is_in_network(ip, network, length),
                _ => false,
            };
        }
        let entry = entry.trim_matches(['[', ']']);
        if entry.starts_with('.') { matches_pattern(&host, &format!("*{entry}")) } else { matches_pattern(&host, entry) }
    })
}

fn is_in_network(ip: IpAddr, network: IpAddr, length: u32) -> bool {
    match (ip, network) {
        (IpAddr::V4(ip), IpAddr::V4(network)) if length <= 32 => {
            let mask = u32::MAX.checked_shl(32 - length).unwrap_or(0);
            ip.to_bits() & mask == network.to_bits() & mask
        }
        (IpAddr::V6(ip), IpAddr::V6(network)) if length <= 128 => {
            let mask = u128::MAX.checked_shl(128 - length).unwrap_or(0);
            ip.to_bits() & mask == network.to_bits() & mask
        }
        _ => false,
    }
}

/// `*` stands for any text, also for none.
fn matches_pattern(text: &str, pattern: &str) -> bool {
    let Some((start, rest)) = pattern.split_once('*') else { return text == pattern };
    let Some(mut text) = text.strip_prefix(start) else { return false };
    let mut parts: Vec<&str> = rest.split('*').collect();
    let end = parts.pop().unwrap_or_default();
    for part in parts {
        let Some(at) = text.find(part) else { return false };
        text = &text[at + part.len()..];
    }
    text.ends_with(end)
}

static IN_USE: OnceLock<Connection> = OnceLock::new();

/// What Zivar uses until it closes, whatever is chosen in the meantime.
pub fn in_use() -> &'static Connection {
    IN_USE.get_or_init(Connection::default)
}

/// Brings the chosen connection to the engine, which must not run yet. When it does, because
/// another Zivar is open, this one has to use the same connection as that one.
#[cfg(target_os = "windows")]
pub fn start(chosen: &Connection) {
    let _ = IN_USE.set(apply(chosen, &crate::storage::app_data_dir(), &crate::storage::normal_data_dir()));
}

#[cfg(any(target_os = "windows", test))]
fn apply(chosen: &Connection, app_dir: &Path, data_dir: &Path) -> Connection {
    let record = app_dir.join("connection.json");
    let earlier: Connection =
        crate::sealed::read(&record).and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
    if !chosen.differs_for_engine(&earlier) && change_dns(data_dir, &chosen.dns, false).is_ok_and(|differs| !differs) {
        return chosen.clone();
    }
    let is_applied = wait_until_free(data_dir, Duration::from_secs(3))
        && change_dns(data_dir, &chosen.dns, true).is_ok()
        && serde_json::to_vec(chosen).is_ok_and(|text| crate::sealed::write(&record, &text).is_ok());
    if is_applied { chosen.clone() } else { earlier }
}

/// Gives a data folder other than the main one the DNS server that is in use.
#[cfg(target_os = "windows")]
pub fn prepare_folder(data_dir: &Path) {
    let _ = change_dns(data_dir, &in_use().dns, true);
}

/// Sets the DNS server in the settings of the engine. Returns whether they had another one.
fn change_dns(data_dir: &Path, dns: &str, write: bool) -> io::Result<bool> {
    const KEY: &str = "dns_over_https";
    let folder = data_dir.join("EBWebView");
    let file = folder.join("Local State");
    let mut state: Map<String, Value> = match std::fs::read(&file) {
        // The file also holds the key to every cookie, so an unreadable one is left alone.
        Ok(text) => serde_json::from_slice(&text)?,
        Err(err) if err.kind() == ErrorKind::NotFound => Map::new(),
        Err(err) => return Err(err),
    };
    // Without "secure" the engine would turn to the DNS server of the system when this one fails.
    let wanted = json!({ "mode": "secure", "templates": dns });
    let differs = match state.get(KEY) {
        Some(now) if dns.is_empty() => now["mode"] == "secure",
        now => !dns.is_empty() && now != Some(&wanted),
    };
    if differs && write {
        if dns.is_empty() {
            state.remove(KEY);
        } else {
            state.insert(KEY.into(), wanted);
        }
        std::fs::create_dir_all(&folder)?;
        // Writing beside the file first keeps the old one if the computer stops halfway.
        let unfinished = folder.join("Local State.zivar");
        std::fs::write(&unfinished, serde_json::to_vec(&state)?)?;
        std::fs::rename(&unfinished, &file)?;
    }
    Ok(differs)
}

/// Waits until no engine uses this data folder. `false` when it still does after `longest`.
#[cfg(any(target_os = "windows", test))]
pub fn wait_until_free(data_dir: &Path, longest: Duration) -> bool {
    // The engine keeps this file open, and Windows deletes it when the engine is gone.
    let lock = data_dir.join("EBWebView").join("lockfile");
    let start = std::time::Instant::now();
    loop {
        match std::fs::OpenOptions::new().write(true).open(&lock) {
            Err(err) if err.kind() != ErrorKind::NotFound => {}
            _ => return true,
        }
        if start.elapsed() >= longest {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Started with this and a process id, Zivar waits until that earlier Zivar is gone.
pub const AFTER_ARG: &str = "--after-exit=";

/// Opens Zivar again as soon as this one has closed. With `restores` it brings back the tabs.
#[cfg(target_os = "windows")]
pub fn reopen_after_exit(restores: bool) {
    use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};

    let Ok(program) = std::env::current_exe() else { return };
    let _ = std::process::Command::new(program)
        .args(restores.then_some(crate::update::RESTORE_ARG))
        .arg(format!("{AFTER_ARG}{}", std::process::id()))
        .spawn();
    // Windows only lets the program in front hand that place to another one.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
}

/// The other half of `reopen_after_exit`, before anything of Zivar is read or opened.
#[cfg(target_os = "windows")]
pub fn wait_for_earlier() {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};

    let earlier = crate::links::options().find_map(|arg| arg.strip_prefix(AFTER_ARG)?.parse::<u32>().ok());
    let Some(id) = earlier else { return };
    unsafe {
        if let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, id) {
            WaitForSingleObject(process, 20_000);
            let _ = CloseHandle(process);
        }
    }
    wait_until_free(&crate::storage::normal_data_dir(), Duration::from_secs(10));
}

// ---- Zivar's own connections ----

/// Where to connect to for a host: at its own addresses, or at those of the proxy in between.
pub fn addresses(host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
    let Some(proxy) = in_use().proxy_for(host) else { return look_up(host, port, &in_use().dns) };
    let (host, port) = proxy.address.rsplit_once(':').ok_or(ErrorKind::InvalidInput)?;
    look_up(host, port.parse().map_err(|_| ErrorKind::InvalidInput)?, &in_use().dns)
        .map_err(|err| io::Error::other(format!("Could not find the proxy {} ({err})", proxy.address)))
}

/// Tells the proxy which host a new connection is for. Does nothing without a proxy.
pub fn greet(stream: &TcpStream, host: &str, port: u16, time_left: Option<Duration>) -> io::Result<()> {
    let Some(proxy) = in_use().proxy_for(host) else { return Ok(()) };
    let limit = Some(time_left.unwrap_or(Duration::from_secs(30)).max(Duration::from_millis(1)));
    stream.set_read_timeout(limit)?;
    stream.set_write_timeout(limit)?;
    let host = host.trim_matches(['[', ']']);
    match proxy.kind {
        ProxyKind::Http => greet_http(stream, proxy, host, port),
        ProxyKind::Socks5 => greet_socks5(stream, host, port),
    }
    .map_err(|err| io::Error::other(format!("The proxy {} did not connect to {host} ({err})", proxy.address)))?;
    stream.set_read_timeout(None)?;
    stream.set_write_timeout(None)
}

/// The name and password for the proxy, when `address` is where it asks for them. A website that
/// asks for a password never gets these.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn login_for(address: &str) -> Option<(String, String)> {
    let connection = in_use();
    let server = &connection.proxy_server;
    (connection.proxy == ProxyMode::Server && is_address_of(address, server) && !server.username.is_empty())
        .then(|| (server.username.clone(), unprotect(&server.password)))
}

fn is_address_of(link: &str, server: &ProxyServer) -> bool {
    let Ok(link) = url::Url::parse(link) else { return false };
    let (Some(host), Some(port)) = (link.host_str(), link.port_or_known_default()) else { return false };
    link.path() == "/" && link.query().is_none() && format!("{host}:{port}") == server.address
}

/// The proxy that stands between Zivar and a host.
pub fn proxy_to(host: &str) -> Option<&'static str> {
    in_use().proxy_for(host).map(|proxy| proxy.address.as_str())
}

/// Whether Zivar's own connections leave everything to the system, as they did before.
pub fn follows_system() -> bool {
    in_use().follows_system()
}

/// Connects to a host the way that the person has chosen.
pub fn open(host: &str, port: u16, timeout: Duration) -> io::Result<TcpStream> {
    let mut failure = io::Error::from(ErrorKind::AddrNotAvailable);
    for address in addresses(host, port)? {
        match TcpStream::connect_timeout(&address, timeout) {
            Ok(stream) => return greet(&stream, host, port, Some(timeout)).map(|()| stream),
            Err(err) => failure = err,
        }
    }
    Err(failure)
}

fn greet_http(mut stream: &TcpStream, proxy: &ProxyServer, host: &str, port: u16) -> io::Result<()> {
    use base64::{Engine, prelude::BASE64_STANDARD};
    let target = if host.contains(':') { format!("[{host}]:{port}") } else { format!("{host}:{port}") };
    let mut request = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n");
    if !proxy.username.is_empty() {
        let login = BASE64_STANDARD.encode(format!("{}:{}", proxy.username, unprotect(&proxy.password)));
        request.push_str(&format!("Proxy-Authorization: Basic {login}\r\n"));
    }
    request.push_str("\r\n");
    stream.write_all(request.as_bytes())?;
    // Byte by byte, because what comes after the answer belongs to the host.
    let mut answer = Vec::new();
    while !answer.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        stream.read_exact(&mut byte)?;
        answer.push(byte[0]);
        if answer.len() > 16 * 1024 {
            return Err(ErrorKind::InvalidData.into());
        }
    }
    let answer = String::from_utf8_lossy(&answer);
    match answer.split(' ').nth(1) {
        Some(status) if answer.starts_with("HTTP/1.") && status.starts_with('2') => Ok(()),
        Some("407") => Err(io::Error::other("it wants a username and password that fit")),
        _ => Err(io::Error::other(answer.lines().next().unwrap_or_default().to_string())),
    }
}

fn greet_socks5(stream: &TcpStream, host: &str, port: u16) -> io::Result<()> {
    let read = |count: usize| {
        let mut bytes = vec![0; count];
        { stream }.read_exact(&mut bytes).map(|()| bytes)
    };
    let send = |bytes: &[u8]| { stream }.write_all(bytes);
    // Version 5, and one way to sign in: none.
    send(&[5, 1, 0])?;
    if read(2)? != [5, 0] {
        return Err(io::Error::other("it only accepts people who sign in"));
    }
    let mut request = vec![5, 1, 0];
    match host.parse() {
        Ok(IpAddr::V4(ip)) => {
            request.push(1);
            request.extend(ip.octets());
        }
        Ok(IpAddr::V6(ip)) => {
            request.push(4);
            request.extend(ip.octets());
        }
        Err(_) => {
            request.push(3);
            request.push(u8::try_from(host.len()).map_err(|_| ErrorKind::InvalidInput)?);
            request.extend(host.as_bytes());
        }
    }
    request.extend(port.to_be_bytes());
    send(&request)?;
    let answer = read(4)?;
    if answer[1] != 0 {
        return Err(io::Error::other(format!("SOCKS error {}", answer[1])));
    }
    // The address that the proxy uses itself, which says nothing to Zivar.
    let length = match answer[3] {
        1 => 4,
        4 => 16,
        _ => usize::from(read(1)?[0]),
    };
    read(length + 2).map(|_| ())
}

// ---- Looking up names ----

fn look_up(host: &str, port: u16, dns: &str) -> io::Result<Vec<SocketAddr>> {
    let host = host.trim_matches(['[', ']']);
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(vec![(ip, port).into()]);
    }
    let name = host.trim_end_matches('.').to_ascii_lowercase();
    // Names in the own network are not known to servers on the internet.
    let is_local = !name.contains('.') || name.ends_with(".local") || name.ends_with(".localhost");
    if dns.is_empty() || is_local {
        return Ok((host, port).to_socket_addrs()?.collect());
    }
    let mut found = addresses_in_hosts_file(&std::fs::read_to_string(hosts_file()).unwrap_or_default(), &name);
    if found.is_empty() {
        found = ask_dns(dns, &name)?;
    }
    Ok(found.into_iter().map(|ip| (ip, port).into()).collect())
}

fn hosts_file() -> std::path::PathBuf {
    match std::env::var_os("SystemRoot") {
        Some(root) => Path::new(&root).join(r"System32\drivers\etc\hosts"),
        None => "/etc/hosts".into(),
    }
}

/// Local development servers such as Laragon keep their names here, so it comes before any server.
fn addresses_in_hosts_file(text: &str, name: &str) -> Vec<IpAddr> {
    text.lines()
        .filter_map(|line| {
            let mut words = line.split('#').next()?.split_whitespace();
            let ip = words.next()?.parse().ok()?;
            words.any(|word| word.eq_ignore_ascii_case(name)).then_some(ip)
        })
        .collect()
}

/// Asks the DNS service for both kinds of addresses of a name.
fn ask_dns(dns: &str, name: &str) -> io::Result<Vec<IpAddr>> {
    let mut failure = io::Error::from(ErrorKind::NotFound);
    for server in dns.split(' ') {
        let (v4, v6) = std::thread::scope(|scope| {
            let v6 = scope.spawn(|| ask_server(server, name, 28));
            (ask_server(server, name, 1), v6.join())
        });
        let v6 = v6.unwrap_or_else(|_| Ok(Vec::new()));
        match (v4, v6) {
            (Err(err), Err(_)) => failure = err,
            (v4, v6) => {
                let mut found = v4.unwrap_or_default();
                found.extend(v6.unwrap_or_default());
                // Services that block a website answer with an address that leads nowhere.
                found.retain(|ip| !ip.is_unspecified());
                if found.is_empty() {
                    return Err(io::Error::new(ErrorKind::NotFound, "the DNS server knows no address for it"));
                }
                return Ok(found);
            }
        }
    }
    Err(failure)
}

fn ask_server(server: &str, name: &str, kind: u16) -> io::Result<Vec<IpAddr>> {
    let question = dns_question(name, kind).ok_or(ErrorKind::InvalidInput)?;
    dns_answer(&post_question(server, &question)?)
        .ok_or_else(|| io::Error::new(ErrorKind::InvalidData, "this is not a DNS server"))
}

/// Sends a DNS message with WinHTTP, because services such as Quad9 insist on HTTP/2, which ureq
/// does not have. Like the engine, it does this without the proxy.
#[cfg(target_os = "windows")]
fn post_question(server: &str, question: &[u8]) -> io::Result<Vec<u8>> {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use windows::Win32::Networking::WinHttp::*;
    use windows::core::{Error, HSTRING, PCWSTR, w};

    const HEADERS: &str = "content-type: application/dns-message\r\naccept: application/dns-message";
    const LONGEST_ANSWER: usize = 64 * 1024;

    /// Closes itself, also when a step in between fails.
    struct Handle(*mut c_void);
    impl Handle {
        fn new(handle: *mut c_void) -> io::Result<Self> {
            if handle.is_null() { Err(Error::from_thread().into()) } else { Ok(Self(handle)) }
        }
    }
    impl Drop for Handle {
        fn drop(&mut self) {
            let _ = unsafe { WinHttpCloseHandle(self.0) };
        }
    }

    // Stays open, so that later questions can use the same connection.
    static SESSION: OnceLock<usize> = OnceLock::new();
    let session = *SESSION.get_or_init(|| unsafe {
        let session = WinHttpOpen(w!("Zivar"), WINHTTP_ACCESS_TYPE_NO_PROXY, PCWSTR::null(), PCWSTR::null(), 0);
        if !session.is_null() {
            let _ = WinHttpSetTimeouts(session, 5000, 5000, 5000, 5000);
            for (option, value) in [
                (WINHTTP_OPTION_CONNECT_RETRIES, 1),
                (WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL, WINHTTP_PROTOCOL_FLAG_HTTP2),
            ] {
                let _ = WinHttpSetOption(Some(session), option, Some(&value.to_ne_bytes()));
            }
        }
        session as usize
    });
    let link = url::Url::parse(server).map_err(io::Error::other)?;
    let host = link.host_str().ok_or(ErrorKind::InvalidInput)?;
    let port = link.port_or_known_default().ok_or(ErrorKind::InvalidInput)?;
    let headers: Vec<u16> = HEADERS.encode_utf16().collect();
    let length = question.len() as u32;
    unsafe {
        let connection = Handle::new(WinHttpConnect(session as *mut c_void, &HSTRING::from(host), port, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            w!("POST"),
            &HSTRING::from(&link[url::Position::BeforePath..url::Position::AfterQuery]),
            PCWSTR::null(),
            PCWSTR::null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        WinHttpSendRequest(request.0, Some(&headers), Some(question.as_ptr().cast()), length, length, 0)?;
        WinHttpReceiveResponse(request.0, null_mut())?;
        let (mut status, mut size) = (0u32, size_of::<u32>() as u32);
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut status).cast()),
            &mut size,
            null_mut(),
        )?;
        if status != 200 {
            return Err(io::Error::other(format!("HTTP status {status}")));
        }
        let mut answer = Vec::new();
        let mut buffer = [0u8; 4096];
        loop {
            let mut count = 0;
            WinHttpReadData(request.0, buffer.as_mut_ptr().cast(), buffer.len() as u32, &mut count)?;
            if count == 0 {
                return Ok(answer);
            }
            answer.extend(&buffer[..count as usize]);
            if answer.len() > LONGEST_ANSWER {
                return Err(ErrorKind::InvalidData.into());
            }
        }
    }
}

/// Other systems always use their own DNS server, see `SUPPORTED`.
#[cfg(not(target_os = "windows"))]
fn post_question(_server: &str, _question: &[u8]) -> io::Result<Vec<u8>> {
    Err(ErrorKind::Unsupported.into())
}

/// A DNS message that asks for one kind of address of a name: 1 for IPv4 and 28 for IPv6.
fn dns_question(name: &str, kind: u16) -> Option<Vec<u8>> {
    let mut message = vec![0, 0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for label in name.split('.') {
        let length = u8::try_from(label.len()).ok().filter(|length| (1..64).contains(length))?;
        message.push(length);
        message.extend(label.as_bytes());
    }
    message.push(0);
    message.extend(kind.to_be_bytes());
    message.extend([0, 1]);
    Some(message)
}

/// The addresses in a DNS message, or `None` when it is not an answer.
fn dns_answer(message: &[u8]) -> Option<Vec<IpAddr>> {
    let number = |at: usize| Some(u16::from_be_bytes([*message.get(at)?, *message.get(at + 1)?]));
    let after_name = |mut at: usize| loop {
        match *message.get(at)? {
            0 => return Some(at + 1),
            // Points at a name earlier in the message.
            length if length >= 0xc0 => return Some(at + 2),
            length => at += 1 + usize::from(length),
        }
    };
    if number(2)? & 0x8000 == 0 {
        return None;
    }
    let mut at = 12;
    for _ in 0..number(4)? {
        at = after_name(at)? + 4;
    }
    let mut found = Vec::new();
    for _ in 0..number(6)? {
        at = after_name(at)?;
        let (kind, length) = (number(at)?, usize::from(number(at + 8)?));
        let data = message.get(at + 10..at + 10 + length)?;
        if kind == 1 {
            found.push(IpAddr::from(<[u8; 4]>::try_from(data).ok()?));
        } else if kind == 28 {
            found.push(IpAddr::from(<[u8; 16]>::try_from(data).ok()?));
        }
        at += 10 + length;
    }
    Some(found)
}

/// Makes sure that a DNS server answers before every website depends on it.
pub fn check_dns(dns: &str) -> Result<(), String> {
    ask_dns(dns, "example.com").map(|_| ()).map_err(|err| {
        format!("This server gave no answer, so nothing was changed. It has to support DNS over HTTPS. ({err})")
    })
}

// ---- The password of the proxy ----

/// Encrypts text so that only this account on this computer can read it again.
#[cfg(target_os = "windows")]
pub fn protect(text: &str) -> String {
    use base64::{Engine, prelude::BASE64_STANDARD};
    protect_bytes(text.as_bytes()).map(|bytes| BASE64_STANDARD.encode(bytes)).unwrap_or_default()
}

#[cfg(target_os = "windows")]
pub fn protect_bytes(bytes: &[u8]) -> Option<Vec<u8>> {
    use windows::Win32::Security::Cryptography::{CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData};
    with_windows_key(bytes, |input, output| unsafe {
        CryptProtectData(input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, output)
    })
}

/// Empty when the text comes from another account or computer.
#[cfg(target_os = "windows")]
pub fn unprotect(text: &str) -> String {
    use base64::{Engine, prelude::BASE64_STANDARD};
    let bytes = BASE64_STANDARD.decode(text).unwrap_or_default();
    unprotect_bytes(&bytes).and_then(|bytes| String::from_utf8(bytes).ok()).unwrap_or_default()
}

#[cfg(target_os = "windows")]
pub fn unprotect_bytes(bytes: &[u8]) -> Option<Vec<u8>> {
    use windows::Win32::Security::Cryptography::{CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData};
    with_windows_key(bytes, |input, output| unsafe {
        CryptUnprotectData(input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, output)
    })
}

#[cfg(target_os = "windows")]
fn with_windows_key(
    bytes: &[u8],
    run: impl FnOnce(
        *const windows::Win32::Security::Cryptography::CRYPT_INTEGER_BLOB,
        *mut windows::Win32::Security::Cryptography::CRYPT_INTEGER_BLOB,
    ) -> windows::core::Result<()>,
) -> Option<Vec<u8>> {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::CRYPT_INTEGER_BLOB;
    if bytes.is_empty() {
        return None;
    }
    let input = CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_ptr().cast_mut() };
    let mut output = CRYPT_INTEGER_BLOB::default();
    run(&input, &mut output).ok()?;
    unsafe {
        let result = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(output.pbData.cast())));
        Some(result)
    }
}

/// Other systems have no proxy setting yet, so nothing is ever stored there.
#[cfg(not(target_os = "windows"))]
pub fn protect(_text: &str) -> String {
    String::new()
}

#[cfg(not(target_os = "windows"))]
pub fn unprotect(_text: &str) -> String {
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn with_proxy(kind: ProxyKind, address: &str, bypass: &str) -> Connection {
        Connection {
            proxy: ProxyMode::Server,
            proxy_server: ProxyServer { kind, address: address.into(), bypass: bypass.into(), ..Default::default() },
            ..Default::default()
        }
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("zivar-connection-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("EBWebView")).unwrap();
        dir
    }

    #[test]
    fn every_way_to_type_a_dns_server_works() {
        let google = "https://8.8.8.8/dns-query https://8.8.4.4/dns-query";
        for typed in ["8.8.8.8", " 8.8.4.4 ", "DNS.google", google] {
            assert_eq!(read_dns(typed).unwrap(), google);
            assert!(is_known_service(&read_dns(typed).unwrap()));
        }
        assert_eq!(read_dns("").unwrap(), "");
        assert_eq!(read_dns("192.168.1.2").unwrap(), "https://192.168.1.2/dns-query");
        assert_eq!(read_dns("2001:db8::1").unwrap(), "https://[2001:db8::1]/dns-query");
        assert_eq!(read_dns("dns.example.com").unwrap(), "https://dns.example.com/dns-query");
        assert_eq!(read_dns("https://dns.nextdns.io/abc123").unwrap(), "https://dns.nextdns.io/abc123");
        assert_eq!(read_dns("https://dns.example.com/q{?dns}").unwrap(), "https://dns.example.com/q");
        for wrong in ["http://dns.example.com/", "tls://dns.example.com", "two words", "https://a.com https://b.com", "https://u:p@a.com/", "https://"] {
            assert!(read_dns(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_proxy_address_always_has_a_port() {
        assert_eq!(read_proxy_address(" proxy.example.com:8080 ").unwrap(), "proxy.example.com:8080");
        assert_eq!(read_proxy_address("socks5://10.0.0.1:1080/").unwrap(), "10.0.0.1:1080");
        assert_eq!(read_proxy_address("10.0.0.1:80").unwrap(), "10.0.0.1:80");
        assert_eq!(read_proxy_address("[::1]:3128").unwrap(), "[::1]:3128");
        for wrong in ["", "proxy.example.com", "proxy.example.com:0", "a:99999", "user:pw@a.com:80", "a.com:80/path", "a b:80", "a.com:80 --x", "a\":80"] {
            assert!(read_proxy_address(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn only_the_proxy_itself_gets_the_password() {
        let server = |address: &str| ProxyServer { address: address.into(), ..Default::default() };
        assert!(is_address_of("http://proxy.example.com:8080", &server("proxy.example.com:8080")));
        assert!(is_address_of("http://proxy.example.com:8080/", &server("proxy.example.com:8080")));
        assert!(is_address_of("http://proxy.example.com/", &server("proxy.example.com:80")));
        for other in ["https://example.com/", "http://proxy.example.com:8081/", "http://proxy.example.com:8080/private", "http://proxy.example.com.evil.com:8080/", ""] {
            assert!(!is_address_of(other, &server("proxy.example.com:8080")), "{other}");
        }
    }

    #[test]
    fn nothing_typed_can_add_an_argument() {
        assert_eq!(read_bypass("*.Test, 192.168.0.0/16\n localhost;").unwrap(), "*.test;192.168.0.0/16;localhost");
        assert_eq!(read_bypass("").unwrap(), "");
        for wrong in ["a\"b", "a=b", "<local>", "a|b"] {
            assert!(read_bypass(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn the_engine_gets_the_proxy_as_arguments() {
        assert_eq!(Connection::default().browser_args(), "");
        assert_eq!(Connection { proxy: ProxyMode::Direct, ..Default::default() }.browser_args(), " --no-proxy-server");
        assert_eq!(with_proxy(ProxyKind::Http, "a.com:80", "").browser_args(), " --proxy-server=http://a.com:80");
        assert_eq!(
            with_proxy(ProxyKind::Socks5, "a.com:1080", "*.test;b.com").browser_args(),
            " --proxy-server=socks5://a.com:1080 --proxy-bypass-list=*.test;b.com"
        );
    }

    #[test]
    fn every_change_that_counts_waits_for_a_restart() {
        let before = with_proxy(ProxyKind::Http, "a.com:80", "");
        let mut after = before.clone();
        after.proxy_server.username = "ravi".into();
        assert!(after.needs_restart(&before) && !after.differs_for_engine(&before));
        after = Connection { dns: "https://1.1.1.1/dns-query".into(), ..before.clone() };
        assert!(after.needs_restart(&before) && after.differs_for_engine(&before));
        // The server is kept for later, but does not count while another mode is chosen.
        let mut off = Connection { proxy: ProxyMode::System, ..before };
        off.proxy_server.username = "ravi".into();
        assert!(!off.needs_restart(&Connection::default()));
    }

    #[test]
    fn listed_addresses_and_this_computer_skip_the_proxy() {
        let list = "*.test;.example.com;intranet;192.168.0.0/16;10.0.*;fd00::/8";
        for host in ["localhost", "a.localhost", "127.0.0.1", "127.8.0.1", "[::1]", "shop.TEST", "a.example.com", "intranet", "192.168.3.4", "10.0.7.7", "[fd12::1]"] {
            assert!(skips_proxy(host, list), "{host}");
        }
        for host in ["example.com", "test", "test.com", "intranet.com", "192.169.0.1", "10.1.0.0", "mylocalhost", "[fe80::1]"] {
            assert!(!skips_proxy(host, list), "{host}");
        }
        assert!(!skips_proxy("example.com", ""));
        assert!(skips_proxy("1.2.3.4", "0.0.0.0/0"));
        assert!(matches_pattern("a-mid-z", "a*mid*z") && !matches_pattern("a-z", "a*mid*z") && !matches_pattern("ab", "ab*b"));
    }

    #[test]
    fn dns_goes_into_the_settings_of_the_engine_and_out_again() {
        let dir = temp_dir("dns");
        let file = dir.join("EBWebView").join("Local State");
        std::fs::write(&file, r#"{"os_crypt":{"encrypted_key":"abc"},"big":13400000000000000}"#).unwrap();
        assert!(!change_dns(&dir, "", true).unwrap());
        assert!(change_dns(&dir, "https://1.1.1.1/dns-query", false).unwrap());
        assert!(change_dns(&dir, "https://1.1.1.1/dns-query", true).unwrap());
        assert!(!change_dns(&dir, "https://1.1.1.1/dns-query", true).unwrap());
        let state: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(state["dns_over_https"], json!({ "mode": "secure", "templates": "https://1.1.1.1/dns-query" }));
        assert!(change_dns(&dir, "", true).unwrap());
        let state: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(state, json!({ "os_crypt": { "encrypted_key": "abc" }, "big": 13400000000000000u64 }));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn damaged_settings_of_the_engine_stay_as_they_are() {
        let dir = temp_dir("damaged");
        let file = dir.join("EBWebView").join("Local State");
        std::fs::write(&file, r#"{"os_crypt":"#).unwrap();
        assert!(change_dns(&dir, "https://1.1.1.1/dns-query", true).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), br#"{"os_crypt":"#);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_choice_counts_once_the_engine_took_it() {
        let dir = temp_dir("apply");
        let dns = Connection { dns: "https://9.9.9.9/dns-query".into(), ..Default::default() };
        assert_eq!(apply(&dns, &dir, &dir), dns);
        assert_eq!(apply(&dns, &dir, &dir), dns);
        // While another Zivar is open, or its settings cannot be changed, the earlier choice stays.
        std::fs::write(dir.join("EBWebView").join("Local State"), "damaged").unwrap();
        let other = Connection { proxy: ProxyMode::Direct, ..Default::default() };
        assert_eq!(apply(&other, &dir, &dir), dns);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn hosts_file_comes_before_the_dns_server() {
        let text = "# comment\n127.0.0.1  shop.test api.test # shop\n::1 shop.test\n#10.0.0.1 shop.test\n";
        assert_eq!(addresses_in_hosts_file(text, "shop.test").len(), 2);
        assert_eq!(addresses_in_hosts_file(text, "api.test"), ["127.0.0.1".parse::<IpAddr>().unwrap()]);
        assert!(addresses_in_hosts_file(text, "comment").is_empty());
    }

    #[test]
    fn dns_messages_can_be_written_and_read() {
        let question = dns_question("example.com", 1).unwrap();
        assert_eq!(&question[12..], b"\x07example\x03com\0\0\x01\0\x01");
        assert!(dns_question("a..b", 1).is_none());
        assert!(dns_question(&"a".repeat(64), 1).is_none());

        let mut answer = question;
        answer[2] = 0x81;
        answer[7] = 2;
        // An alias, which points back at the name of the question, and then its address.
        answer.extend(b"\xc0\x0c\0\x05\0\x01\0\0\0\x3c\0\x02\xc0\x0c");
        answer.extend(b"\xc0\x0c\0\x01\0\x01\0\0\0\x3c\0\x04\x01\x02\x03\x04");
        assert_eq!(dns_answer(&answer).unwrap(), ["1.2.3.4".parse::<IpAddr>().unwrap()]);
        for length in 0..answer.len() {
            assert!(dns_answer(&answer[..length]).is_none(), "{length}");
        }
        assert!(dns_answer(b"<!DOCTYPE html><html><body>not DNS</body></html>").is_none());
    }

    /// Answers one connection with `replies`, and returns what arrived before each of them.
    fn proxy_that_says(replies: Vec<(usize, &'static [u8])>) -> (TcpStream, std::thread::JoinHandle<Vec<Vec<u8>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            replies
                .iter()
                .map(|(length, reply)| {
                    let mut request = vec![0; *length];
                    socket.read_exact(&mut request).unwrap();
                    socket.write_all(reply).unwrap();
                    request
                })
                .collect()
        });
        (stream, server)
    }

    #[test]
    fn an_http_proxy_opens_the_way() {
        const REQUEST: &[u8] = b"CONNECT a.com:443 HTTP/1.1\r\nHost: a.com:443\r\n\r\n";
        let (mut stream, server) = proxy_that_says(vec![(REQUEST.len(), b"HTTP/1.1 200 OK\r\nVia: x\r\n\r\nhello")]);
        greet_http(&stream, &ProxyServer::default(), "a.com", 443).unwrap();
        let mut rest = [0; 5];
        stream.read_exact(&mut rest).unwrap();
        assert_eq!(&rest, b"hello");
        assert_eq!(server.join().unwrap(), [REQUEST]);

        let (stream, _server) = proxy_that_says(vec![(REQUEST.len(), b"HTTP/1.1 407 No\r\n\r\n")]);
        let refusal = greet_http(&stream, &ProxyServer::default(), "a.com", 443).unwrap_err();
        assert!(refusal.to_string().contains("password"));
    }

    #[test]
    fn a_socks_proxy_looks_up_the_name_itself() {
        let (mut stream, server) = proxy_that_says(vec![(3, &[5, 0]), (12, b"\x05\0\0\x01\x01\x02\x03\x04\0\x50hello")]);
        greet_socks5(&stream, "a.com", 443).unwrap();
        let mut rest = [0; 5];
        stream.read_exact(&mut rest).unwrap();
        assert_eq!(&rest, b"hello");
        assert_eq!(server.join().unwrap()[1], b"\x05\x01\0\x03\x05a.com\x01\xbb");

        let (stream, _server) = proxy_that_says(vec![(3, &[5, 0xff])]);
        assert!(greet_socks5(&stream, "a.com", 443).is_err());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn a_password_is_readable_only_through_windows() {
        let stored = protect("rahasia ✓");
        assert!(!stored.is_empty() && !stored.contains("rahasia"));
        assert_eq!(unprotect(&stored), "rahasia ✓");
        assert_eq!(protect(""), "");
        assert_eq!(unprotect("not encrypted"), "");
    }
}
