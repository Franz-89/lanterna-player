//! The machine's network interfaces and the ffmpeg lookup the cast needs.

use super::*;

// ---------------------------------------------------------------------------------------------
// Local network interfaces
// ---------------------------------------------------------------------------------------------

/// Name prefixes of interfaces that are never the home network: containers, virtual machines,
/// VPNs and overlay networks. The TV is not behind any of them.
pub(super) const VIRTUAL_PREFIXES: [&str; 17] = [
    "docker",
    "br-",
    "virbr",
    "veth",
    "vnet",
    "tun",
    "tap",
    "wg",
    "tailscale",
    "zt",
    "vmnet",
    "vboxnet",
    "lxc",
    "lxdbr",
    "podman",
    "cni",
    "flannel",
];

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

pub(super) fn is_virtual(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    VIRTUAL_PREFIXES.iter().any(|p| name.starts_with(p))
}

/// IPv4 addresses to search from: interfaces that are up, not loopback, not point-to-point, not
/// virtual, with an address in a private range (10/8, 172.16/12, 192.168/16).
pub fn usable_addresses(interfaces: &[Interface]) -> Vec<Ipv4Addr> {
    let eligible = interfaces
        .iter()
        .filter(|i| i.up && !i.loopback && !i.point_to_point && !is_virtual(&i.name));
    unique_private_ipv4(eligible.map(|i| i.address))
}

/// The private subnets of the usable interfaces as `(address, prefix length)`, in the order of
/// [`usable_addresses`]. The phone remote offers its link on the first one a phone can reach.
pub fn usable_subnets(interfaces: &[Interface]) -> Vec<(Ipv4Addr, u8)> {
    let eligible = interfaces
        .iter()
        .filter(|i| i.up && !i.loopback && !i.point_to_point && !is_virtual(&i.name));
    let mut seen = Vec::new();
    for i in eligible {
        if i.address.is_private() && !seen.iter().any(|(a, _)| *a == i.address) {
            seen.push((i.address, i.prefix));
        }
    }
    seen
}

/// The IPv4 addresses of this computer's interfaces, from `getifaddrs`.
pub fn local_interfaces() -> Vec<Interface> {
    let mut head: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: `head` is a valid out pointer; the list it receives is freed below.
    if unsafe { libc::getifaddrs(&mut head) } != 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut at = head;
    while !at.is_null() {
        // SAFETY: `at` is a node of the list `getifaddrs` returned, valid until `freeifaddrs`.
        let entry = unsafe { &*at };
        at = entry.ifa_next;
        if entry.ifa_addr.is_null() || entry.ifa_name.is_null() {
            continue;
        }
        // SAFETY: the address pointer is non-null and points to a `sockaddr` of the family it says.
        if i32::from(unsafe { (*entry.ifa_addr).sa_family }) != libc::AF_INET {
            continue;
        }
        // SAFETY: the family is AF_INET, so the address is a `sockaddr_in`.
        let raw = unsafe {
            (*entry.ifa_addr.cast::<libc::sockaddr_in>())
                .sin_addr
                .s_addr
        };
        // SAFETY: the name is a NUL-terminated string owned by the list.
        let name = unsafe { std::ffi::CStr::from_ptr(entry.ifa_name) }
            .to_string_lossy()
            .into_owned();
        let flags = entry.ifa_flags as libc::c_int;
        let prefix = if entry.ifa_netmask.is_null() {
            0
        } else {
            // SAFETY: the netmask of an IPv4 address is a `sockaddr_in` too.
            let mask = unsafe {
                (*entry.ifa_netmask.cast::<libc::sockaddr_in>())
                    .sin_addr
                    .s_addr
            };
            u32::from_be(mask).count_ones() as u8
        };
        out.push(Interface {
            name,
            up: flags & libc::IFF_UP != 0,
            loopback: flags & libc::IFF_LOOPBACK != 0,
            point_to_point: flags & libc::IFF_POINTOPOINT != 0,
            address: Ipv4Addr::from(u32::from_be(raw)),
            prefix,
        });
    }
    // SAFETY: `head` came from `getifaddrs` and is not used after this.
    unsafe { libc::freeifaddrs(head) };
    out
}

/// The addresses to search from: the usable interfaces, or when the filter leaves none (an odd
/// setup, a bridge with an unusual name) the address the system would use to reach the LAN.
pub fn search_addresses() -> Vec<Ipv4Addr> {
    let found = usable_addresses(&local_interfaces());
    if !found.is_empty() {
        return found;
    }
    match local_ip_towards(IpAddr::V4(Ipv4Addr::new(239, 255, 255, 250))) {
        Ok(IpAddr::V4(ip)) if ip.is_private() => vec![ip],
        _ => Vec::new(),
    }
}

// ---------------------------------------------------------------------------------------------
// ffmpeg
// ---------------------------------------------------------------------------------------------

/// A regular file that can be run.
pub(super) fn is_executable(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// The `ffmpeg` to use: one next to the program (a bundled build), else the first on `path_var`
/// (in the Flatpak it is `/app/bin/ffmpeg`, which is on `PATH`).
pub fn pick_ffmpeg(exe_dir: Option<&Path>, path_var: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    let beside = exe_dir
        .map(|d| d.join("ffmpeg"))
        .filter(|p| is_executable(p));
    beside.or_else(|| {
        std::env::split_paths(path_var?)
            .map(|d| d.join("ffmpeg"))
            .find(|p| is_executable(p))
    })
}

/// [`pick_ffmpeg`] for this process. `None` when there is no ffmpeg: a file the TV plays as it is
/// can still be cast, anything that needs a conversion cannot.
pub fn find_ffmpeg() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok();
    pick_ffmpeg(
        exe.as_deref().and_then(Path::parent),
        std::env::var_os("PATH").as_deref(),
    )
}
