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
        // SAFETY: the pointer is null or points to a socket address of the list.
        let Some(address) = (unsafe { ipv4(entry.ifa_addr) }) else {
            continue;
        };
        // SAFETY: the same, for the netmask of an IPv4 address.
        let prefix = unsafe { netmask_prefix(entry.ifa_netmask) };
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
            prefix,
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

/// The prefix length in the netmask of an IPv4 address, 0 when there is none.
///
/// # Safety
/// `mask` is null or points to a socket address as long as the system says.
unsafe fn netmask_prefix(mask: *const libc::sockaddr) -> u8 {
    if mask.is_null() {
        return 0;
    }
    // macOS leaves out the zero bytes at the end of a mask (and may not set its family): it says how many bytes
    // there are, and reading more would leave the list.
    #[cfg(target_vendor = "apple")]
    // SAFETY: `sa_len` is the first byte of every socket address there.
    let len = usize::from(unsafe { mask.cast::<u8>().read() });
    #[cfg(not(target_vendor = "apple"))]
    let len = size_of::<libc::sockaddr_in>();
    // SAFETY: `len` bytes are there.
    prefix_of(unsafe { std::slice::from_raw_parts(mask.cast::<u8>(), len) })
}

/// [`netmask_prefix`] of the bytes of a mask, which may stop before the address does.
fn prefix_of(mask: &[u8]) -> u8 {
    let mut octets = [0u8; 4];
    let start = std::mem::offset_of!(libc::sockaddr_in, sin_addr);
    for (octet, byte) in octets.iter_mut().zip(mask.iter().skip(start)) {
        *octet = *byte;
    }
    u32::from_be_bytes(octets).leading_ones() as u8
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
