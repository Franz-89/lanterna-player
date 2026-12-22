//! The IPv4 addresses of this computer's network interfaces on Linux and macOS, from `getifaddrs`: where to
//! search for TVs from, and the networks a phone can reach the remote on. Which names are a home network is
//! the app's rule. Windows has its own list (adapters carry a type there).

#![allow(unsafe_code)]

use std::ffi::CStr;
use std::net::Ipv4Addr;

/// One IPv4 address of a network interface.
#[derive(Debug, Clone, PartialEq)]
pub struct Interface {
    pub name: String,
    pub up: bool,
    pub loopback: bool,
    /// A point-to-point link (a VPN): the TV is never at its far end.
    pub point_to_point: bool,
    pub address: Ipv4Addr,
    /// Length of the network prefix (24 for 255.255.255.0); 0 when the system gave no netmask.
    pub prefix: u8,
}

/// Every IPv4 address of this computer, in the order the system lists them.
pub fn interfaces() -> Vec<Interface> {
    let mut head: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: `head` is a valid out pointer; the list it receives is freed below.
    if unsafe { libc::getifaddrs(&mut head) } != 0 {
        log::warn!("cannot list the network interfaces");
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut at = head;
    while !at.is_null() {
        // SAFETY: `at` is a node of the list `getifaddrs` returned, valid until `freeifaddrs`.
        let entry = unsafe { &*at };
        at = entry.ifa_next;
        if entry.ifa_name.is_null() {
            continue;
        }
        // SAFETY: both pointers are null or point to a socket address of the list.
        let (address, mask) = unsafe { (ipv4(entry.ifa_addr), ipv4(entry.ifa_netmask)) };
        let Some(address) = address else {
            continue;
        };
        // SAFETY: the name is a NUL-terminated string owned by the list.
        let name = unsafe { CStr::from_ptr(entry.ifa_name) }
            .to_string_lossy()
            .into_owned();
        let flags = entry.ifa_flags as libc::c_int;
        out.push(Interface {
            name,
            up: flags & libc::IFF_UP != 0,
            loopback: flags & libc::IFF_LOOPBACK != 0,
            point_to_point: flags & libc::IFF_POINTOPOINT != 0,
            address,
            prefix: mask.map_or(0, |m| u32::from(m).leading_ones() as u8),
        });
    }
    // SAFETY: `head` came from `getifaddrs` and is not used after this.
    unsafe { libc::freeifaddrs(head) };
    out
}

/// The IPv4 address in a socket address, if it is one.
///
/// # Safety
/// `address` is null or points to a socket address as long as its family says.
unsafe fn ipv4(address: *const libc::sockaddr) -> Option<Ipv4Addr> {
    // SAFETY: not null; the family tells how to read the rest.
    if address.is_null() || i32::from(unsafe { (*address).sa_family }) != libc::AF_INET {
        return None;
    }
    // SAFETY: an `AF_INET` address is a `sockaddr_in`; it is read without assuming its alignment.
    let raw = unsafe { address.cast::<libc::sockaddr_in>().read_unaligned() };
    Some(Ipv4Addr::from(u32::from_be(raw.sin_addr.s_addr)))
}

/// The `(address, prefix length)` of the interfaces a TV or a phone can be behind, each address once: up, not
/// loopback, not point-to-point, in a private range (10/8, 172.16/12, 192.168/16), with a name the app accepts.
pub fn home_networks(
    interfaces: &[Interface],
    accepts_name: impl Fn(&str) -> bool,
) -> Vec<(Ipv4Addr, u8)> {
    let mut out: Vec<(Ipv4Addr, u8)> = Vec::new();
    for i in interfaces {
        let usable = i.up && !i.loopback && !i.point_to_point && i.address.is_private();
        if usable && accepts_name(&i.name) && !out.iter().any(|(a, _)| *a == i.address) {
            out.push((i.address, i.prefix));
        }
    }
    out
}

#[cfg(test)]
mod tests;
