//! Local network adapters: which ones a TV search and the stream server can use.

use lanterna_core::cast::discovery::unique_private_ipv4;
use std::net::Ipv4Addr;
use windows::Win32::NetworkManagement::IpHelper::{
    GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses,
    IP_ADAPTER_ADDRESSES_LH,
};
use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};

/// `IF_TYPE_ETHERNET_CSMACD`.
const IF_ETHERNET: u32 = 6;

/// `IF_TYPE_IEEE80211`.
const IF_WIFI: u32 = 71;

/// Words in an adapter's name or description that mark a virtual adapter (the TV is never behind one).
const VIRTUAL_MARKERS: [&str; 6] = [
    "vethernet",
    "hyper-v",
    "virtualbox",
    "vmware",
    "wsl",
    "virtual",
];

/// Words in the name of a Hyper-V `vEthernet` adapter that mark a host-only network (the "Default
/// Switch" NAT, WSL, an internal switch). A `vEthernet` adapter without them is an external switch:
/// the PC's physical network card is bound to it and holds the LAN address.
const HOST_ONLY_SWITCH_MARKERS: [&str; 4] = ["default switch", "wsl", "nat", "internal"];

/// What matters of a network adapter for the search.
#[derive(Debug, Clone, PartialEq)]
pub struct AdapterInfo {
    pub name: String,
    pub description: String,
    pub if_type: u32,
    pub up: bool,
    pub addresses: Vec<(Ipv4Addr, u8)>,
}

pub(crate) fn is_virtual(adapter: &AdapterInfo) -> bool {
    let name = adapter.name.to_lowercase();
    if name.contains("vethernet") {
        return HOST_ONLY_SWITCH_MARKERS.iter().any(|m| name.contains(m));
    }
    let text = format!("{} {}", adapter.name, adapter.description).to_lowercase();
    VIRTUAL_MARKERS.iter().any(|m| text.contains(m))
}

/// IPv4 addresses to search from: adapters that are up, Ethernet or Wi-Fi, not virtual, with an
/// address in a private range (10/8, 172.16/12, 192.168/16). VPNs are other interface types.
pub fn usable_addresses(adapters: &[AdapterInfo]) -> Vec<Ipv4Addr> {
    unique_private_ipv4(usable_subnets(adapters).map(|(address, _)| address))
}

pub(crate) fn usable_subnets(
    adapters: &[AdapterInfo],
) -> impl Iterator<Item = (Ipv4Addr, u8)> + '_ {
    adapters
        .iter()
        .filter(|a| a.up && matches!(a.if_type, IF_ETHERNET | IF_WIFI) && !is_virtual(a))
        .flat_map(|a| a.addresses.iter().copied())
        .filter(|(address, _)| address.is_private())
}

/// The adapters of this PC (IPv4 only), from `GetAdaptersAddresses`.
pub fn local_adapters() -> Vec<AdapterInfo> {
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size = 16 * 1024u32;
    let mut buf: Vec<u64> = Vec::new();
    let mut ok = false;
    for _ in 0..4 {
        buf = vec![0u64; (size as usize).div_ceil(8)];
        let head = buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: `buf` is at least `size` bytes and 8-aligned.
        let rc = unsafe {
            GetAdaptersAddresses(u32::from(AF_INET.0), flags, None, Some(head), &mut size)
        };
        match rc {
            0 => {
                ok = true;
                break;
            }
            111 => continue, // ERROR_BUFFER_OVERFLOW: `size` now holds the needed length
            _ => break,
        }
    }
    let mut out = Vec::new();
    if !ok {
        log::warn!("cast: cannot list the network adapters");
        return out;
    }
    let mut adapter = buf.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
    // SAFETY: walks the linked list the OS wrote into `buf`, which is alive for the whole walk.
    unsafe {
        while !adapter.is_null() {
            let a = &*adapter;
            let mut addresses = Vec::new();
            let mut u = a.FirstUnicastAddress;
            while !u.is_null() {
                let sock = (*u).Address.lpSockaddr;
                if !sock.is_null() && (*sock).sa_family == AF_INET {
                    addresses.push((
                        Ipv4Addr::from(
                            (*sock.cast::<SOCKADDR_IN>())
                                .sin_addr
                                .S_un
                                .S_addr
                                .to_ne_bytes(),
                        ),
                        (*u).OnLinkPrefixLength,
                    ));
                }
                u = (*u).Next;
            }
            out.push(AdapterInfo {
                name: a.FriendlyName.to_string().unwrap_or_default(),
                description: a.Description.to_string().unwrap_or_default(),
                if_type: a.IfType,
                up: a.OperStatus.0 == 1,
                addresses,
            });
            adapter = a.Next;
        }
    }
    out
}
