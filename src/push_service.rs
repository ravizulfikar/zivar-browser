//! Talks to a web push server and decrypts what it sends.
//!
//! WebView2 has no push service, so Zivar keeps the connection itself. The protocol is the one
//! of Mozilla's autopush, which anyone can also host: https://mozilla-services.github.io/autopush-rs/

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes128Gcm, Nonce};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hkdf::Hkdf;
use p256::elliptic_curve::sec1::ToSec1Point;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant, SystemTime};
use tungstenite::client::{IntoClientRequest, uri_mode};
use tungstenite::stream::{MaybeTlsStream, Mode};
use tungstenite::{Message, WebSocket, client_tls};

const NETWORK_TIMEOUT: Duration = Duration::from_secs(15);
/// The server drops a connection that takes more than four seconds to answer its ping.
const POLL: Duration = Duration::from_secs(1);
/// The server pings every five minutes, so a longer silence means that the connection may be gone.
const QUIET: Duration = Duration::from_secs(6 * 60);
const RETRY_FIRST: Duration = Duration::from_secs(5);
const RETRY_LONGEST: Duration = Duration::from_secs(10 * 60);

pub fn encode(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Reads base64 in either alphabet, because sites and servers use both.
pub fn decode(text: &str) -> Option<Vec<u8>> {
    let text = text.trim().trim_end_matches('=').replace('+', "-").replace('/', "_");
    URL_SAFE_NO_PAD.decode(text).ok()
}

/// A new name for a subscription, in the form of a random UUID.
pub fn new_channel_id() -> Option<String> {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).ok()?;
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    Some(format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]))
}

/// What a site's server needs to encrypt a message, and what we need to read it.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Keys {
    private_key: String,
    pub p256dh: String,
    pub auth: String,
}

impl Keys {
    pub fn generate() -> Option<Self> {
        // Nearly every 32 bytes are a valid key, so one more try is already very unlikely.
        for _ in 0..4 {
            let (mut secret, mut auth) = ([0u8; 32], [0u8; 16]);
            getrandom::fill(&mut secret).ok()?;
            getrandom::fill(&mut auth).ok()?;
            if let Ok(key) = p256::SecretKey::from_slice(&secret) {
                return Some(Self {
                    private_key: encode(&secret),
                    p256dh: encode(key.public_key().to_sec1_point(false).as_bytes()),
                    auth: encode(&auth),
                });
            }
        }
        None
    }

    /// Reads a message in the current encoding (RFC 8291) or the older one that some senders keep.
    pub fn decrypt(&self, data: &[u8], headers: &HashMap<String, String>) -> Option<Vec<u8>> {
        match headers.get("encoding").map(String::as_str) {
            Some("aesgcm") => self.decrypt_aesgcm(data, headers),
            _ => self.decrypt_aes128gcm(data),
        }
    }

    fn shared_secret(&self, sender: &[u8]) -> Option<[u8; 32]> {
        let secret = p256::SecretKey::from_slice(&decode(&self.private_key)?).ok()?;
        let sender = p256::PublicKey::from_sec1_bytes(sender).ok()?;
        let shared = secret.diffie_hellman(&sender);
        shared.raw_secret_bytes().as_slice().try_into().ok()
    }

    fn decrypt_aes128gcm(&self, data: &[u8]) -> Option<Vec<u8>> {
        let salt = data.get(..16)?;
        let record_size = u32::from_be_bytes(data.get(16..20)?.try_into().ok()?) as usize;
        let key_end = 21 + *data.get(20)? as usize;
        let sender = data.get(21..key_end)?;
        let records = data.get(key_end..)?;

        let info = [b"WebPush: info\0", decode(&self.p256dh)?.as_slice(), sender].concat();
        let ikm: [u8; 32] = derive(&decode(&self.auth)?, &self.shared_secret(sender)?, &info)?;
        let key: [u8; 16] = derive(salt, &ikm, b"Content-Encoding: aes128gcm\0")?;
        let nonce: [u8; 12] = derive(salt, &ikm, b"Content-Encoding: nonce\0")?;

        let mut text = Vec::new();
        open_records(&key, &nonce, records, record_size, |mut record, last| {
            // Padding is zeros after a mark: 2 in the last record and 1 in the others.
            while record.last() == Some(&0) {
                record.pop();
            }
            if record.pop()? != if last { 2 } else { 1 } {
                return None;
            }
            text.append(&mut record);
            Some(())
        })?;
        Some(text)
    }

    fn decrypt_aesgcm(&self, data: &[u8], headers: &HashMap<String, String>) -> Option<Vec<u8>> {
        let encryption = headers.get("encryption")?;
        let salt = decode(header_field(encryption, "salt")?)?;
        let sender = decode(header_field(headers.get("crypto_key")?, "dh")?)?;
        let record_size = match header_field(encryption, "rs") {
            Some(size) => size.parse::<usize>().ok()?,
            None => 4096,
        };

        let own = decode(&self.p256dh)?;
        let mut context = b"P-256\0".to_vec();
        for key in [&own, &sender] {
            context.extend(u16::try_from(key.len()).ok()?.to_be_bytes());
            context.extend(key);
        }
        let ikm: [u8; 32] = derive(
            &decode(&self.auth)?,
            &self.shared_secret(&sender)?,
            b"Content-Encoding: auth\0",
        )?;
        let key: [u8; 16] =
            derive(&salt, &ikm, &[b"Content-Encoding: aesgcm\0", context.as_slice()].concat())?;
        let nonce: [u8; 12] =
            derive(&salt, &ikm, &[b"Content-Encoding: nonce\0", context.as_slice()].concat())?;

        let mut text = Vec::new();
        // Here the record size leaves out the 16 bytes that prove the record is genuine.
        open_records(&key, &nonce, data, record_size.checked_add(16)?, |record, _| {
            let padding = u16::from_be_bytes(record.get(..2)?.try_into().ok()?) as usize;
            text.extend(record.get(2 + padding..)?);
            Some(())
        })?;
        Some(text)
    }
}

fn derive<const N: usize>(salt: &[u8], secret: &[u8], info: &[u8]) -> Option<[u8; N]> {
    let mut out = [0u8; N];
    Hkdf::<Sha256>::new(Some(salt), secret).expand(info, &mut out).ok()?;
    Some(out)
}

fn open_records(
    key: &[u8; 16],
    nonce: &[u8; 12],
    data: &[u8],
    record_size: usize,
    mut each: impl FnMut(Vec<u8>, bool) -> Option<()>,
) -> Option<()> {
    if record_size < 18 || data.is_empty() {
        return None;
    }
    let cipher = Aes128Gcm::new_from_slice(key).ok()?;
    let count = data.len().div_ceil(record_size);
    for (i, record) in data.chunks(record_size).enumerate() {
        let mut nonce = *nonce;
        for (n, c) in nonce[4..].iter_mut().zip((i as u64).to_be_bytes()) {
            *n ^= c;
        }
        each(cipher.decrypt(&Nonce::from(nonce), record).ok()?, i + 1 == count)?;
    }
    Some(())
}

/// Finds a value in a header such as `keyid=p256dh;dh=BNo..., p256ecdsa=BCk...`.
fn header_field<'a>(header: &'a str, name: &str) -> Option<&'a str> {
    header.split([';', ',']).find_map(|part| {
        let (key, value) = part.trim().split_once('=')?;
        key.trim().eq_ignore_ascii_case(name).then(|| value.trim().trim_matches('"'))
    })
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Incoming {
    #[serde(rename = "channelID")]
    pub channel: String,
    pub version: String,
    #[serde(default)]
    pub data: Option<String>,
    #[serde(default)]
    pub headers: Option<HashMap<String, String>>,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(tag = "messageType", rename_all = "snake_case")]
enum FromServer {
    Hello {
        uaid: String,
        #[serde(default)]
        status: u32,
    },
    Register {
        #[serde(rename = "channelID")]
        channel: String,
        status: u32,
        #[serde(default, rename = "pushEndpoint")]
        endpoint: String,
    },
    Notification(Incoming),
    #[serde(other)]
    Other,
}

#[derive(Debug)]
pub enum Event {
    /// The server knows us by this name. When it is new, it has forgotten every subscription.
    Identified(String),
    Registered { channel: String, endpoint: Option<String> },
    Message(Incoming),
}

enum Command {
    Register { channel: String, key: String },
    Unregister { channel: String },
    Ack { channel: String, version: String },
}

/// The connection to the push server. It ends when this is dropped.
pub struct Client {
    commands: Sender<Command>,
}

impl Client {
    pub fn start(server: String, uaid: String, report: impl Fn(Event) + Send + 'static) -> Self {
        let (commands, queue) = channel();
        std::thread::spawn(move || run(&server, uaid, &queue, &report));
        Self { commands }
    }

    /// Asks for an address that a site's server can send to. `key` is that server's public key.
    pub fn register(&self, channel: String, key: String) {
        let _ = self.commands.send(Command::Register { channel, key });
    }

    pub fn unregister(&self, channel: String) {
        let _ = self.commands.send(Command::Unregister { channel });
    }

    /// Tells the server that a message has arrived, or it would send it again.
    pub fn ack(&self, channel: String, version: String) {
        let _ = self.commands.send(Command::Ack { channel, version });
    }
}

type Socket = WebSocket<MaybeTlsStream<TcpStream>>;

fn run(server: &str, mut uaid: String, queue: &Receiver<Command>, report: &impl Fn(Event)) {
    let mut wait = RETRY_FIRST;
    loop {
        let connected_at = Instant::now();
        if let Some(mut socket) = connect(server, &mut uaid, report) {
            if !serve(&mut socket, queue, report) {
                let _ = socket.close(None);
                let _ = socket.flush();
                return;
            }
        }
        // A connection that held for a while starts over with short waits.
        if connected_at.elapsed() > RETRY_LONGEST {
            wait = RETRY_FIRST;
        }
        if !wait_to_retry(queue, wait, report) {
            return;
        }
        wait = (wait * 2).min(RETRY_LONGEST);
    }
}

/// Sites must not wait long for an answer that cannot come, so a new subscription fails at once
/// while there is no connection. `false` when the browser closes.
fn wait_to_retry(queue: &Receiver<Command>, wait: Duration, report: &impl Fn(Event)) -> bool {
    let until = Instant::now() + wait;
    loop {
        match queue.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(Command::Register { channel, .. }) => {
                report(Event::Registered { channel, endpoint: None });
                return true;
            }
            // The server repeats a message that got no answer, and an address that is no longer
            // wanted is reported again when its next message comes.
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout) => return true,
            Err(RecvTimeoutError::Disconnected) => return false,
        }
    }
}

fn connect(server: &str, uaid: &mut String, report: &impl Fn(Event)) -> Option<Socket> {
    let mut request = server.into_client_request().ok()?;
    let agent = concat!("ZivarBrowser/", env!("CARGO_PKG_VERSION"));
    request.headers_mut().insert("User-Agent", agent.parse().ok()?);
    let host = request.uri().host()?.to_string();
    let mode = uri_mode(request.uri()).ok()?;
    let port = request.uri().port_u16().unwrap_or(match mode {
        Mode::Plain => 80,
        Mode::Tls => 443,
    });

    let tcp = (host.trim_matches(['[', ']']), port)
        .to_socket_addrs()
        .ok()?
        .find_map(|address| TcpStream::connect_timeout(&address, NETWORK_TIMEOUT).ok())?;
    tcp.set_read_timeout(Some(NETWORK_TIMEOUT)).ok()?;
    tcp.set_write_timeout(Some(NETWORK_TIMEOUT)).ok()?;
    let _ = tcp.set_nodelay(true);
    let (mut socket, _) = client_tls(request, tcp).ok()?;

    let hello = serde_json::json!({
        "messageType": "hello", "uaid": uaid.as_str(), "use_webpush": true, "broadcasts": {},
    });
    socket.send(Message::text(hello.to_string())).ok()?;
    loop {
        if let Message::Text(text) = socket.read().ok()? {
            match serde_json::from_str(text.as_str()) {
                Ok(FromServer::Hello { uaid: name, status: 200 }) => {
                    *uaid = name.clone();
                    report(Event::Identified(name));
                    break;
                }
                Ok(FromServer::Hello { .. }) => return None,
                _ => {}
            }
        }
    }
    let tcp = match socket.get_ref() {
        MaybeTlsStream::Plain(tcp) => tcp,
        MaybeTlsStream::NativeTls(tls) => tls.get_ref(),
        _ => return None,
    };
    tcp.set_nonblocking(true).ok()?;
    Some(socket)
}

/// Passes messages both ways until the connection breaks (`true`) or the browser closes (`false`).
fn serve(socket: &mut Socket, queue: &Receiver<Command>, report: &impl Fn(Event)) -> bool {
    let mut registering: Vec<String> = Vec::new();
    let mut last_heard = Instant::now();
    let mut pinged = false;
    let mut clock = SystemTime::now();
    let goes_on = loop {
        // Everything that has arrived.
        let broken = loop {
            match socket.read() {
                Ok(message) => {
                    last_heard = Instant::now();
                    pinged = false;
                    let Message::Text(text) = message else { continue };
                    match serde_json::from_str(text.as_str()) {
                        Ok(FromServer::Register { channel, status, endpoint }) => {
                            registering.retain(|c| *c != channel);
                            let endpoint = (status == 200 && !endpoint.is_empty()).then_some(endpoint);
                            report(Event::Registered { channel, endpoint });
                        }
                        Ok(FromServer::Notification(message)) => report(Event::Message(message)),
                        _ => {}
                    }
                }
                Err(e) => break !is_waiting(&e),
            }
        };
        if broken {
            break true;
        }

        // After sleep the connection is often dead without either side knowing it.
        let slept = clock.elapsed().is_ok_and(|passed| passed > POLL * 30);
        clock = SystemTime::now();
        if (slept || last_heard.elapsed() > QUIET) && !pinged {
            pinged = true;
            last_heard = Instant::now();
            if !sent(socket.send(Message::Ping(Vec::new().into()))) {
                break true;
            }
        } else if pinged && last_heard.elapsed() > NETWORK_TIMEOUT {
            break true;
        }

        let command = match queue.recv_timeout(POLL) {
            Ok(command) => command,
            Err(RecvTimeoutError::Timeout) => {
                if !sent(socket.flush()) {
                    break true;
                }
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => break false,
        };
        let message = match command {
            Command::Register { channel, key } => {
                registering.push(channel.clone());
                serde_json::json!({ "messageType": "register", "channelID": channel, "key": key })
            }
            Command::Unregister { channel } => {
                serde_json::json!({ "messageType": "unregister", "channelID": channel })
            }
            Command::Ack { channel, version } => serde_json::json!({
                "messageType": "ack",
                "updates": [{ "channelID": channel, "version": version, "code": 100 }],
            }),
        };
        if !sent(socket.send(Message::text(message.to_string()))) {
            break true;
        }
    };
    for channel in registering {
        report(Event::Registered { channel, endpoint: None });
    }
    goes_on
}

/// The socket does not block, so "nothing yet" also comes as an error.
fn is_waiting(error: &tungstenite::Error) -> bool {
    matches!(error, tungstenite::Error::Io(e) if e.kind() == ErrorKind::WouldBlock)
}

/// What could not be sent yet stays with the socket and goes out with the next flush.
fn sent(result: tungstenite::Result<()>) -> bool {
    result.or_else(|e| if is_waiting(&e) { Ok(()) } else { Err(e) }).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// The receiver of the example in RFC 8291.
    fn example_keys() -> Keys {
        Keys {
            private_key: "q1dXpw3UpT5VOmu_cf_v6ih07Aems3njxI-JWgLcM94".into(),
            p256dh: "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4".into(),
            auth: "BTBZMqHH6r4Tts7J_aSIgg".into(),
        }
    }

    #[test]
    fn reads_the_example_of_the_standard() {
        let data = decode(
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN",
        )
        .unwrap();
        let text = example_keys().decrypt(&data, &HashMap::new()).unwrap();
        assert_eq!(text, b"When I grow up, I want to be a watermelon");
    }

    /// Made with the `http_ece` package, with padding and records of 40 bytes.
    #[test]
    fn reads_both_encodings_in_several_records() {
        let expected = format!("{}é", "halo ".repeat(12));
        let new = decode("DGv6ra1nlYgDCS1FRnbzlwAAAChBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_NntdaQrr7ek6cu-8VtQVX_GmF1ds1aqmBSmqgKKro37uurYuUnvJbZLvtUkfRZTD-QYuALtYskHvSXPjHumzDypDQV7nSaFpSMs7SB6BoYy_yp6QR_Ao1gMHb3B3XSW1t74rhoEbGGx1pAyxDR9wr7R33JcFM").unwrap();
        let text = example_keys().decrypt(&new, &HashMap::new()).unwrap();
        assert_eq!(String::from_utf8(text).unwrap(), expected);

        let old = decode("4qlZRDzRuP31tuAP7rzYhKwxeHFhinCAsw09n4lrigkUKz8zIbv_onH564Zjh7jNfTECvhd_Gb1V7PVpw2arOg8F7eP-VE2TKMqCa9kPfMPhk8Iv9y44TE6FPjJhun5_8SeeBGc3kg").unwrap();
        let headers = HashMap::from([
            ("encoding".to_string(), "aesgcm".to_string()),
            ("encryption".to_string(), "keyid=p256dh;salt=DGv6ra1nlYgDCS1FRnbzlw;rs=40".to_string()),
            ("crypto_key".to_string(), "keyid=p256dh;dh=BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8;p256ecdsa=BAAA".to_string()),
        ]);
        let text = example_keys().decrypt(&old, &headers).unwrap();
        assert_eq!(String::from_utf8(text).unwrap(), expected);
    }

    #[test]
    fn refuses_what_it_cannot_read() {
        let keys = Keys::generate().unwrap();
        assert_eq!(decode(&keys.p256dh).unwrap().len(), 65);
        for data in [&[][..], &[0; 20], &[0xff; 200]] {
            assert!(keys.decrypt(data, &HashMap::new()).is_none());
        }
        let mut data = vec![0u8; 16];
        data.extend([0, 0, 0, 0, 0]);
        assert!(keys.decrypt(&data, &HashMap::new()).is_none());
    }

    #[test]
    fn channel_ids_are_random_uuids() {
        let id = new_channel_id().unwrap();
        assert_eq!((id.len(), id.as_bytes()[14]), (36, b'4'));
        assert_ne!(id, new_channel_id().unwrap());
    }

    #[test]
    fn subscribes_receives_and_confirms() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("ws://{}/", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let mut socket = tungstenite::accept(listener.accept().unwrap().0).unwrap();
            let read = |socket: &mut WebSocket<TcpStream>| -> serde_json::Value {
                loop {
                    if let Message::Text(text) = socket.read().unwrap() {
                        return serde_json::from_str(text.as_str()).unwrap();
                    }
                }
            };
            let hello = read(&mut socket);
            assert_eq!((&hello["messageType"], &hello["uaid"]), (&"hello".into(), &"old".into()));
            let say = |socket: &mut WebSocket<TcpStream>, json: &str| {
                socket.send(Message::text(json)).unwrap();
            };
            say(&mut socket, r#"{"messageType":"hello","uaid":"new","status":200,"use_webpush":true,"broadcasts":{}}"#);
            let register = read(&mut socket);
            assert_eq!((&register["channelID"], &register["key"]), (&"c1".into(), &"k".into()));
            say(&mut socket, r#"{"messageType":"register","channelID":"c1","status":200,"pushEndpoint":"https://p/1"}"#);
            say(&mut socket, r#"{"messageType":"broadcast","broadcasts":{}}"#);
            say(&mut socket, r#"{"messageType":"notification","channelID":"c1","version":"v1","data":"AAA","headers":{"encoding":"aes128gcm"}}"#);
            let ack = read(&mut socket);
            assert_eq!((&ack["messageType"], &ack["updates"][0]["version"]), (&"ack".into(), &"v1".into()));
        });

        let (tell, events) = channel();
        let client = Client::start(address, "old".into(), move |event| {
            let _ = tell.send(event);
        });
        let next = || events.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(matches!(next(), Event::Identified(uaid) if uaid == "new"));
        client.register("c1".into(), "k".into());
        assert!(matches!(next(), Event::Registered { endpoint: Some(e), .. } if e == "https://p/1"));
        let Event::Message(message) = next() else { panic!() };
        assert_eq!((message.version.as_str(), message.data.as_deref()), ("v1", Some("AAA")));
        client.ack(message.channel, message.version);
        server.join().unwrap();
    }

    #[test]
    fn a_subscription_fails_soon_without_a_connection() {
        // A free port that nothing listens on.
        let address = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let (tell, events) = channel();
        let client = Client::start(format!("ws://{address}/"), String::new(), move |event| {
            let _ = tell.send(event);
        });
        client.register("c1".into(), "k".into());
        let event = events.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(matches!(event, Event::Registered { endpoint: None, .. }));
    }
}
