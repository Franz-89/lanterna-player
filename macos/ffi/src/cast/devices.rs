//! The local network adapters and the TVs found on the network.

use super::*;

/// What matters of a network interface for the search.
#[derive(Debug, Clone, PartialEq)]
pub struct AdapterInfo {
    pub name: String,
    pub up: bool,
    pub loopback: bool,
    pub point_to_point: bool,
    pub addresses: Vec<Ipv4Addr>,
}

/// IPv4 addresses to search from: interfaces that are up, Ethernet or Wi-Fi (`enN` on a Mac; the
/// virtual machine bridges, VPNs (`utun`, point to point), AirDrop (`awdl`) and the like are other
/// names), with an address in a private range (10/8, 172.16/12, 192.168/16).
pub fn usable_addresses(adapters: &[AdapterInfo]) -> Vec<Ipv4Addr> {
    let eligible = adapters
        .iter()
        .filter(|a| a.up && !a.loopback && !a.point_to_point && is_ethernet_name(&a.name));
    lc::cast::discovery::unique_private_ipv4(eligible.flat_map(|a| a.addresses.iter().copied()))
}

/// `en0`, `en1`...: the names macOS gives to Ethernet, Wi-Fi, Thunderbolt and USB network adapters.
pub(crate) fn is_ethernet_name(name: &str) -> bool {
    name.strip_prefix("en")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// The interfaces of this Mac (IPv4 only), from `getifaddrs`.
pub fn local_adapters() -> Vec<AdapterInfo> {
    let mut head: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: `head` is a valid out-pointer; the list it receives is freed below.
    if unsafe { libc::getifaddrs(&mut head) } != 0 {
        log::warn!("cast: cannot list the network interfaces");
        return Vec::new();
    }
    let mut out: Vec<AdapterInfo> = Vec::new();
    let mut at = head;
    while !at.is_null() {
        // SAFETY: `at` is a node of the list `getifaddrs` returned, valid until `freeifaddrs`.
        let entry = unsafe { &*at };
        at = entry.ifa_next;
        if entry.ifa_addr.is_null() {
            continue;
        }
        // SAFETY: `ifa_addr` is not null; its family tells how to read it.
        if i32::from(unsafe { (*entry.ifa_addr).sa_family }) != libc::AF_INET {
            continue;
        }
        // SAFETY: an `AF_INET` address is a `sockaddr_in`.
        let raw = unsafe {
            (*entry.ifa_addr.cast::<libc::sockaddr_in>())
                .sin_addr
                .s_addr
        };
        let ip = Ipv4Addr::from(raw.to_ne_bytes());
        // SAFETY: `ifa_name` is a NUL-terminated string of the node.
        let name = unsafe { std::ffi::CStr::from_ptr(entry.ifa_name) }
            .to_string_lossy()
            .into_owned();
        let flags = entry.ifa_flags as libc::c_int;
        match out.iter_mut().find(|a| a.name == name) {
            Some(a) => a.addresses.push(ip),
            None => out.push(AdapterInfo {
                name,
                up: flags & libc::IFF_UP != 0,
                loopback: flags & libc::IFF_LOOPBACK != 0,
                point_to_point: flags & libc::IFF_POINTOPOINT != 0,
                addresses: vec![ip],
            }),
        }
    }
    // SAFETY: `head` came from `getifaddrs` and is not used after this.
    unsafe { libc::freeifaddrs(head) };
    out
}

// The TVs found on the network (their description, identity, the search and the expiry of the list)
// are the core's; this bridge searches with the remembered TVs probed even when no interface is usable.
pub(super) use lc::cast::discovery::discover;
pub use lc::cast::discovery::{CastDevice, KnownDevice, merge_devices};
