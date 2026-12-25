//! Lets the video tools connect the way that the person chose for Zivar. They know neither its
//! DNS server nor all of its proxies, so they get a proxy of Zivar itself while they run. It
//! only listens on this computer, and only answers those who know its password.

use std::io::{self, BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use base64::{Engine, prelude::BASE64_STANDARD};
use url::Url;

use crate::connection;

const TIMEOUT: Duration = Duration::from_secs(20);
const LONGEST_REQUEST: u64 = 64 * 1024;

pub struct Relay {
    address: SocketAddr,
    password: String,
    is_over: Arc<AtomicBool>,
}

impl Relay {
    pub fn start() -> io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let relay = Self { address: listener.local_addr()?, password: new_password()?, is_over: Arc::default() };
        let expected = format!("Basic {}", BASE64_STANDARD.encode(format!("zivar:{}", relay.password)));
        let is_over = Arc::clone(&relay.is_over);
        std::thread::spawn(move || {
            for client in listener.incoming() {
                if is_over.load(Ordering::Acquire) {
                    break;
                }
                let (Ok(client), expected) = (client, expected.clone()) else { continue };
                std::thread::spawn(move || _ = serve(&client, &expected));
            }
        });
        Ok(relay)
    }

    pub fn address(&self) -> String {
        format!("http://zivar:{}@{}", self.password, self.address)
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::Release);
        // Wakes the thread that waits for the next connection.
        let _ = TcpStream::connect_timeout(&self.address, Duration::from_secs(1));
    }
}

fn new_password() -> io::Result<String> {
    let mut bytes = [0; 24];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn serve(client: &TcpStream, expected: &str) -> io::Result<()> {
    client.set_read_timeout(Some(TIMEOUT))?;
    let mut reader = BufReader::new(client.take(LONGEST_REQUEST));
    let mut head: Vec<String> = Vec::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        head.push(line.to_string());
    }
    let refuse = |status: &str| {
        let answer = format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        { client }.write_all(answer.as_bytes())
    };
    let value = |line: &str, name: &str| {
        let (key, value) = line.split_once(':')?;
        key.eq_ignore_ascii_case(name).then(|| value.trim().to_string())
    };
    if !head.iter().any(|line| value(line, "Proxy-Authorization").as_deref() == Some(expected)) {
        return refuse("407 Proxy Authentication Required");
    }
    let words: Vec<&str> = head.first().map(|line| line.split(' ').collect()).unwrap_or_default();
    let [method, target, _] = words[..] else { return refuse("400 Bad Request") };
    let is_tunnel = method == "CONNECT";
    let Some(url) = Url::parse(&if is_tunnel { format!("https://{target}") } else { target.to_string() }).ok() else {
        return refuse("400 Bad Request");
    };
    let (Some(host), Some(port)) = (url.host_str(), url.port_or_known_default()) else { return refuse("400 Bad Request") };
    let Ok(server) = connection::open(host.trim_matches(['[', ']']), port, TIMEOUT) else { return refuse("502 Bad Gateway") };
    if is_tunnel {
        { client }.write_all(b"HTTP/1.1 200 Connected\r\n\r\n")?;
    } else {
        // One request for each connection, so that what follows needs no reading along.
        let path = url[url::Position::BeforePath..url::Position::AfterQuery].to_string();
        let mut request = format!("{method} {path} HTTP/1.1\r\n");
        for line in &head[1..] {
            let name = line.split(':').next().unwrap_or_default().to_ascii_lowercase();
            if !matches!(name.as_str(), "proxy-authorization" | "proxy-connection" | "connection") {
                request += &format!("{line}\r\n");
            }
        }
        request += "Connection: close\r\n\r\n";
        { &server }.write_all(request.as_bytes())?;
    }
    { &server }.write_all(reader.buffer())?;
    drop(reader);
    client.set_read_timeout(None)?;
    std::thread::scope(|scope| {
        scope.spawn(|| pass_on(client, &server));
        pass_on(&server, client);
    });
    Ok(())
}

/// Copies until one side is done, and then tells the other.
fn pass_on(mut from: &TcpStream, mut to: &TcpStream) {
    let _ = io::copy(&mut from, &mut to);
    let _ = to.shutdown(Shutdown::Write);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Answers one request and returns what it got.
    fn server() -> (SocketAddr, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let thread = std::thread::spawn(move || {
            let (mut client, _) = listener.accept().unwrap();
            let mut request = [0; 4096];
            let count = client.read(&mut request).unwrap();
            client.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nya").unwrap();
            String::from_utf8_lossy(&request[..count]).into_owned()
        });
        (address, thread)
    }

    fn ask(relay: &Relay, request: &str) -> String {
        let mut client = TcpStream::connect(relay.address).unwrap();
        client.write_all(request.as_bytes()).unwrap();
        client.shutdown(Shutdown::Write).unwrap();
        let mut answer = String::new();
        client.read_to_string(&mut answer).unwrap();
        answer
    }

    fn login(relay: &Relay) -> String {
        format!("Proxy-Authorization: Basic {}", BASE64_STANDARD.encode(format!("zivar:{}", relay.password)))
    }

    #[test]
    fn requests_and_tunnels_arrive() {
        let relay = Relay::start().unwrap();
        let (address, thread) = server();
        let answer = ask(&relay, &format!("GET http://{address}/a?b=1 HTTP/1.1\r\nHost: {address}\r\n{}\r\n\r\n", login(&relay)));
        assert!(answer.ends_with("ya"), "{answer}");
        let request = thread.join().unwrap();
        assert!(request.starts_with("GET /a?b=1 HTTP/1.1\r\n") && !request.contains("Proxy-"), "{request}");

        let (address, thread) = server();
        let answer = ask(&relay, &format!("CONNECT {address} HTTP/1.1\r\n{}\r\n\r\nhalo", login(&relay)));
        assert!(answer.starts_with("HTTP/1.1 200") && answer.ends_with("ya"), "{answer}");
        assert_eq!(thread.join().unwrap(), "halo");
    }

    #[test]
    fn strangers_get_nothing() {
        let relay = Relay::start().unwrap();
        for login in ["", "Proxy-Authorization: Basic eml2YXI6MQ==\r\n"] {
            let answer = ask(&relay, &format!("CONNECT 127.0.0.1:9 HTTP/1.1\r\n{login}\r\n"));
            assert!(answer.starts_with("HTTP/1.1 407"), "{answer}");
        }
    }
}
