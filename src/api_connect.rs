//! Connections of the API client and the updates. They differ from those of ureq in three ways:
//! every address of a host gets a chance soon, a request can be stopped while its server is still
//! silent, and they use the DNS server and the proxy that the person chose for Zivar.
//!
//! Windows spends two seconds on a local address that no one listens on. `localhost` starts with
//! the IPv6 one, while most development servers only listen on the other.

use std::cell::RefCell;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::time::{Duration, Instant};
use ureq::config::{Config, ConfigBuilder};
use ureq::http::Uri;
use ureq::typestate::AgentScope;
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{
    Buffers, ConnectProxyConnector, ConnectionDetails, Connector, Either, LazyBuffers,
    NativeTlsConnector, NextTimeout, Transport,
};

use crate::connection;
use crate::networks::Network;

/// How long an address may take before the next one is tried beside it.
const HEAD_START: Duration = Duration::from_millis(250);
/// The same for this computer, which answers at once or not at all.
const LOCAL_HEAD_START: Duration = Duration::from_millis(20);

pub fn agent(config: ConfigBuilder<AgentScope>) -> ureq::Agent {
    agent_through(config, None)
}

/// The same through one of several networks. `None` leaves the choice to the system.
pub fn agent_through(mut config: ConfigBuilder<AgentScope>, network: Option<Network>) -> ureq::Agent {
    if !connection::follows_system() {
        // Without this, ureq would still use a proxy from the environment variables.
        config = config.proxy(None);
    }
    let connector = ().chain(ConnectProxyConnector::default()).chain(Direct { network }).chain(NativeTlsConnector::default());
    ureq::Agent::with_parts(config.build(), connector, ChosenResolver::default())
}

/// Finds the addresses to connect to. Those are of the proxy when it stands in between.
#[derive(Debug, Default)]
struct ChosenResolver(DefaultResolver);

impl Resolver for ChosenResolver {
    fn resolve(&self, uri: &Uri, config: &Config, timeout: NextTimeout) -> Result<ResolvedSocketAddrs, ureq::Error> {
        if connection::follows_system() {
            return self.0.resolve(uri, config, timeout);
        }
        let (host, port) = target(uri)?;
        let addresses = connection::addresses(host, port).map_err(|err| match err.kind() {
            ErrorKind::NotFound => ureq::Error::HostNotFound,
            _ => err.into(),
        })?;
        if addresses.is_empty() {
            return Err(ureq::Error::HostNotFound);
        }
        let mut result = self.empty();
        addresses.into_iter().take(16).for_each(|address| result.push(address));
        Ok(result)
    }
}

fn target(uri: &Uri) -> Result<(&str, u16), ureq::Error> {
    let host = uri.host().ok_or(ureq::Error::HostNotFound)?;
    Ok((host, uri.port_u16().unwrap_or(if uri.scheme_str() == Some("https") { 443 } else { 80 })))
}

/// Ends a request from another thread by closing the connection that it uses.
#[derive(Clone, Default)]
pub struct Stop(Arc<Mutex<Stopping>>);

#[derive(Default)]
struct Stopping {
    is_stopped: bool,
    socket: Weak<TcpStream>,
}

thread_local! {
    /// The connection may come from an earlier request, so it looks up here who uses it now.
    static CURRENT: RefCell<Stop> = RefCell::default();
}

impl Stop {
    pub fn stop(&self) {
        let Ok(mut stopping) = self.0.lock() else { return };
        stopping.is_stopped = true;
        if let Some(socket) = stopping.socket.upgrade() {
            let _ = socket.shutdown(Shutdown::Both);
            // Windows lets a read that already waits go on until the server hangs up as well.
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::io::AsRawSocket;
                use windows::Win32::{Foundation::HANDLE, System::IO::CancelIoEx};
                let _ = unsafe { CancelIoEx(HANDLE(socket.as_raw_socket() as _), None) };
            }
        }
    }

    pub fn is_stopped(&self) -> bool {
        self.0.lock().is_ok_and(|stopping| stopping.is_stopped)
    }

    /// Runs a request that `stop` can end. Afterwards its connection may serve another one, so
    /// it is let go.
    pub fn during<T>(&self, run: impl FnOnce() -> T) -> T {
        CURRENT.set(self.clone());
        let result = run();
        CURRENT.take();
        if let Ok(mut stopping) = self.0.lock() {
            stopping.socket = Weak::new();
        }
        result
    }

    fn uses(&self, socket: &Arc<TcpStream>) -> io::Result<()> {
        if let Ok(mut stopping) = self.0.lock() {
            if stopping.is_stopped {
                return Err(ErrorKind::ConnectionAborted.into());
            }
            stopping.socket = Arc::downgrade(socket);
        }
        Ok(())
    }
}

#[derive(Debug)]
struct Direct {
    network: Option<Network>,
}

impl<In: Transport> Connector<In> for Direct {
    type Out = Either<In, Connection>;

    fn connect(
        &self,
        details: &ConnectionDetails,
        chained: Option<In>,
    ) -> Result<Option<Self::Out>, ureq::Error> {
        if let Some(proxy) = chained {
            return Ok(Some(Either::A(proxy)));
        }
        let time_left = limit(details.timeout)?;
        let network = self.network.clone();
        let socket = first_to_answer(&details.addrs, time_left, move |address| match (&network, time_left) {
            (Some(network), _) => network.connect(address, time_left),
            (None, Some(time_left)) => TcpStream::connect_timeout(&address, time_left),
            (None, None) => TcpStream::connect(address),
        })
        .map_err(|err| match details.uri.host().and_then(connection::proxy_to) {
            Some(proxy) if err.kind() != ErrorKind::TimedOut => {
                io::Error::other(format!("the proxy {proxy} does not answer ({err})")).into()
            }
            _ => explain(err, details.timeout, time_left),
        })?;
        if !connection::follows_system() {
            let (host, port) = target(details.uri)?;
            connection::greet(&socket, host, port, time_left)?;
        }
        let _ = socket.set_nodelay(true);
        let buffers = LazyBuffers::new(details.config.input_buffer_size(), details.config.output_buffer_size());
        Ok(Some(Either::B(Connection { socket: Arc::new(socket), buffers })))
    }
}

/// Starts with the first address, and with the next when that one fails or takes its time.
fn first_to_answer<T: Send + 'static>(
    addresses: &[SocketAddr],
    time_left: Option<Duration>,
    connect: impl Fn(SocketAddr) -> io::Result<T> + Clone + Send + 'static,
) -> io::Result<T> {
    if let [only] = addresses {
        return connect(*only);
    }
    let start = Instant::now();
    let (tell, answers) = mpsc::channel();
    let mut coming = addresses.iter();
    let mut busy = 0;
    let mut failure = io::Error::from(ErrorKind::AddrNotAvailable);
    loop {
        let mut head_start = None;
        if let Some(&address) = coming.next() {
            let (connect, tell) = (connect.clone(), tell.clone());
            // Nobody listens any more once another address was faster, and the socket then closes.
            std::thread::spawn(move || tell.send(connect(address)));
            busy += 1;
            if coming.len() > 0 {
                head_start = Some(if address.ip().is_loopback() { LOCAL_HEAD_START } else { HEAD_START });
            }
        } else if busy == 0 {
            return Err(failure);
        }
        let time_left = time_left.map(|limit| limit.saturating_sub(start.elapsed()));
        let answer = match head_start.into_iter().chain(time_left).min() {
            Some(wait) => answers.recv_timeout(wait).ok(),
            None => answers.recv().ok(),
        };
        match answer {
            Some(Ok(socket)) => return Ok(socket),
            Some(Err(err)) => {
                busy -= 1;
                failure = err;
            }
            None if time_left.is_some_and(|limit| start.elapsed() >= limit) => {
                return Err(ErrorKind::TimedOut.into());
            }
            None => {}
        }
    }
}

struct Connection {
    socket: Arc<TcpStream>,
    buffers: LazyBuffers,
}

impl std::fmt::Debug for Connection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.socket.fmt(f)
    }
}

impl Transport for Connection {
    fn buffers(&mut self) -> &mut dyn Buffers {
        &mut self.buffers
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
        let timeout = timeout.for_write();
        let time_left = limit(timeout)?;
        CURRENT.with_borrow(|stop| stop.uses(&self.socket))?;
        self.socket.set_write_timeout(time_left)?;
        (&*self.socket)
            .write_all(&self.buffers.output()[..amount])
            .map_err(|err| explain(err, timeout, time_left))
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, ureq::Error> {
        let timeout = timeout.for_read();
        let time_left = limit(timeout)?;
        CURRENT.with_borrow(|stop| stop.uses(&self.socket))?;
        // macOS refuses this once the server hung up, while its last words can still be read.
        let _ = self.socket.set_read_timeout(time_left);
        let space = self.buffers.input_append_buf();
        let read = loop {
            match (&*self.socket).read(space) {
                Err(err) if err.kind() == ErrorKind::Interrupted => {}
                read => break read.map_err(|err| explain(err, timeout, time_left))?,
            }
        };
        self.buffers.input_appended(read);
        Ok(read > 0)
    }

    /// Only a connection without anything to read can be used again: the server neither hung up
    /// nor sent something that nobody asked for.
    fn is_open(&mut self) -> bool {
        if self.socket.set_nonblocking(true).is_err() {
            return false;
        }
        let is_quiet = matches!(self.socket.peek(&mut [0]), Err(err) if err.kind() == ErrorKind::WouldBlock);
        self.socket.set_nonblocking(false).is_ok() && is_quiet
    }
}

/// The time that is left, or `None` without a limit. A socket does not accept zero.
fn limit(timeout: NextTimeout) -> Result<Option<Duration>, ureq::Error> {
    if timeout.after.is_not_happening() {
        Ok(None)
    } else if timeout.after.is_zero() {
        Err(ureq::Error::Timeout(timeout.reason))
    } else {
        Ok(Some(*timeout.after))
    }
}

/// Systems differ in how they say that the time of a socket is up. Without a limit it was not ours.
fn explain(err: io::Error, timeout: NextTimeout, time_left: Option<Duration>) -> ureq::Error {
    match err.kind() {
        ErrorKind::TimedOut | ErrorKind::WouldBlock if time_left.is_some() => ureq::Error::Timeout(timeout.reason),
        _ => err.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Port 1 never answers in time, port 2 refuses, and the others connect.
    fn connect(address: SocketAddr) -> io::Result<u16> {
        match address.port() {
            1 => {
                std::thread::sleep(Duration::from_secs(3));
                Err(ErrorKind::TimedOut.into())
            }
            2 => Err(ErrorKind::ConnectionRefused.into()),
            port => Ok(port),
        }
    }

    fn addresses(ports: &[u16]) -> Vec<SocketAddr> {
        ports.iter().map(|&port| ([127, 0, 0, 1], port).into()).collect()
    }

    #[test]
    fn a_silent_address_does_not_hold_up_the_next() {
        let start = Instant::now();
        assert_eq!(first_to_answer(&addresses(&[1, 2, 3]), None, connect).unwrap(), 3);
        assert_eq!(first_to_answer(&addresses(&[4, 1]), None, connect).unwrap(), 4);
        assert!(start.elapsed() < Duration::from_secs(1), "{:?}", start.elapsed());
    }

    #[test]
    fn the_last_failure_is_told() {
        let kind = |ports: &[u16], limit| {
            first_to_answer(&addresses(ports), limit, connect).unwrap_err().kind()
        };
        assert_eq!(kind(&[2, 2], None), ErrorKind::ConnectionRefused);
        assert_eq!(kind(&[], None), ErrorKind::AddrNotAvailable);
        let start = Instant::now();
        assert_eq!(kind(&[1, 2], Some(Duration::from_millis(100))), ErrorKind::TimedOut);
        assert!(start.elapsed() < Duration::from_secs(1), "{:?}", start.elapsed());
    }
}
