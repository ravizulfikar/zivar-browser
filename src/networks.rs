//! The connections to the internet that this computer has at the same time, such as Wi-Fi and a
//! phone on a cable. A download can use several of them, each for some of its parts.

use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpStream};
use std::time::Duration;

use serde::Serialize;

use crate::connection;
use crate::download_rules::DownloadSettings;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Network {
    /// The name that Windows shows for it.
    pub name: String,
    /// `wifi`, `mobile`, `ethernet` or `other`.
    pub kind: &'static str,
    /// Belongs to a program on this computer, so it leads through one of the others.
    pub is_virtual: bool,
    #[serde(skip)]
    pub address: Ipv4Addr,
    /// The number by which Windows knows it.
    #[serde(skip)]
    pub index: u32,
}

impl Network {
    /// Connects through this network instead of the one that the system prefers.
    pub fn connect(&self, to: SocketAddr, time_left: Option<Duration>) -> io::Result<TcpStream> {
        use socket2::{Domain, Protocol, Socket, Type};
        if !to.is_ipv4() {
            return Err(io::ErrorKind::AddrNotAvailable.into());
        }
        let socket = Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP))?;
        #[cfg(target_os = "windows")]
        leave_through(&socket, self.index)?;
        socket.bind(&SocketAddr::V4(SocketAddrV4::new(self.address, 0)).into())?;
        match time_left {
            Some(time_left) => socket.connect_timeout(&to.into(), time_left)?,
            None => socket.connect(&to.into())?,
        }
        Ok(socket.into())
    }
}

/// The address alone does not decide about the way out, so this says it as well.
#[cfg(target_os = "windows")]
fn leave_through(socket: &socket2::Socket, index: u32) -> io::Result<()> {
    use std::os::windows::io::AsRawSocket;
    use windows::Win32::Networking::WinSock::{IP_UNICAST_IF, IPPROTO_IP, SOCKET, setsockopt};

    // This one option of IPv4 wants the number in the order of the network.
    let value = index.to_be_bytes();
    let result = unsafe { setsockopt(SOCKET(socket.as_raw_socket() as usize), IPPROTO_IP.0, IP_UNICAST_IF, Some(&value)) };
    if result == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// Whether this system can tell its networks apart.
pub fn are_supported() -> bool {
    cfg!(target_os = "windows")
}

/// The networks for a download by the choice of the person. Fewer than two are not worth it.
pub fn chosen(settings: &DownloadSettings, host: &str) -> Vec<Network> {
    // A proxy is one place that everything goes through.
    if !settings.all_networks || connection::proxy_to(host).is_some() {
        return Vec::new();
    }
    choose(list(), &settings.networks)
}

fn choose(networks: Vec<Network>, names: &[String]) -> Vec<Network> {
    let is_chosen = |network: &Network| if names.is_empty() { !network.is_virtual } else { names.contains(&network.name) };
    networks.into_iter().filter(is_chosen).take(8).collect()
}

/// All networks that lead somewhere, the real ones first.
#[cfg(not(target_os = "windows"))]
pub fn list() -> Vec<Network> {
    Vec::new()
}

#[cfg(target_os = "windows")]
pub fn list() -> Vec<Network> {
    use windows::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_SUCCESS};
    use windows::Win32::NetworkManagement::IpHelper::{
        GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
        GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};

    let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    // Of numbers that are as large as the strictest field, so that the first entry lies right.
    let mut buffer: Vec<u64> = Vec::new();
    let mut size = 32 * 1024u32;
    loop {
        buffer.resize(size as usize / 8 + 1, 0);
        let first = buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        match unsafe { GetAdaptersAddresses(AF_INET.0.into(), flags, None, Some(first), &mut size) } {
            code if code == ERROR_SUCCESS.0 => break,
            code if code == ERROR_BUFFER_OVERFLOW.0 && size < 4 * 1024 * 1024 => {}
            _ => return Vec::new(),
        }
    }
    let mut networks = Vec::new();
    let mut next = buffer.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
    while !next.is_null() {
        // The list lies in the buffer, which lives until the end of this function.
        let adapter = unsafe { &*next };
        next = adapter.Next;
        if adapter.OperStatus != IfOperStatusUp || adapter.FirstGatewayAddress.is_null() || adapter.FirstUnicastAddress.is_null() {
            continue;
        }
        let address = unsafe {
            let socket = (*adapter.FirstUnicastAddress).Address.lpSockaddr.cast::<SOCKADDR_IN>();
            if socket.is_null() || (*socket).sin_family != AF_INET {
                continue;
            }
            Ipv4Addr::from((*socket).sin_addr.S_un.S_addr.to_ne_bytes())
        };
        if address.is_loopback() || address.is_link_local() {
            continue;
        }
        let name = unsafe { adapter.FriendlyName.to_string() }.unwrap_or_default();
        let description = unsafe { adapter.Description.to_string() }.unwrap_or_default();
        let index = unsafe { adapter.Anonymous1.Anonymous.IfIndex };
        let kind = kind_of(adapter.IfType, &name, &description);
        networks.push(Network { is_virtual: is_virtual(&name, &description), kind, name, address, index });
    }
    networks.sort_by_key(|network| network.is_virtual);
    networks
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn kind_of(code: u32, name: &str, description: &str) -> &'static str {
    let text = format!("{name} {description}").to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| text.contains(word));
    // Phones on a cable count as Ethernet for Windows.
    if matches!(code, 243 | 244) || has(&["ndis", "tether", "iphone", "android", "mobile", "cellular"]) {
        "mobile"
    } else if code == 71 {
        "wifi"
    } else if code == 6 {
        "ethernet"
    } else {
        "other"
    }
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn is_virtual(name: &str, description: &str) -> bool {
    const SIGNS: [&str; 19] = [
        "vethernet", "hyper-v", "wsl", "docker", "vmware", "vmnet", "virtual", "vbox", "tailscale", "zerotier", "npcap",
        "wireguard", "wintun", "warp", "openvpn", "tap-", "vpn", "bridge", "pseudo",
    ];
    let text = format!("{name} {description}").to_lowercase();
    SIGNS.iter().any(|sign| text.contains(sign))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn network(name: &str, is_virtual: bool) -> Network {
        Network { name: name.into(), kind: "other", is_virtual, address: Ipv4Addr::LOCALHOST, index: 1 }
    }

    #[test]
    fn programs_have_networks_that_do_not_count() {
        assert!(is_virtual("vEthernet (WSL)", "Hyper-V Virtual Ethernet Adapter") && is_virtual("Kantor", "TAP-Windows Adapter V9"));
        assert!(!is_virtual("Wi-Fi", "Intel(R) Wi-Fi 6 AX201 160MHz") && !is_virtual("Ethernet 2", "Remote NDIS based Internet Sharing Device"));
        let all = vec![network("Wi-Fi", false), network("Ethernet", false), network("VPN", true)];
        let names = |chosen: Vec<Network>| chosen.into_iter().map(|network| network.name).collect::<Vec<_>>();
        assert_eq!(names(choose(all.clone(), &[])), ["Wi-Fi", "Ethernet"]);
        assert_eq!(names(choose(all, &["VPN".into(), "Gone".into()])), ["VPN"]);
    }

    #[test]
    fn phones_are_told_from_cables() {
        assert_eq!(kind_of(6, "Ethernet 2", "Remote NDIS based Internet Sharing Device"), "mobile");
        assert_eq!(kind_of(6, "Ethernet", "Realtek PCIe GbE Family Controller"), "ethernet");
        assert_eq!(kind_of(71, "Wi-Fi", "Intel(R) Wi-Fi 6"), "wifi");
        assert_eq!(kind_of(71, "Wi-Fi", "TP-Link Wireless USB Adapter"), "wifi");
    }
}
