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

pub(super) fn is_virtual(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    VIRTUAL_PREFIXES.iter().any(|p| name.starts_with(p))
}

/// The private networks a TV or a phone can be on, as `(address, prefix length)`: the interfaces that are up, not
/// loopback, not point-to-point and not virtual. The phone remote offers its link on the first one a phone can
/// reach.
pub fn local_networks() -> Vec<(Ipv4Addr, u8)> {
    home_networks(&interfaces(), |name| !is_virtual(name))
}

/// The addresses to search from: the usable interfaces, or when the filter leaves none (an odd
/// setup, a bridge with an unusual name) the address the system would use to reach the LAN.
pub fn search_addresses() -> Vec<Ipv4Addr> {
    let found: Vec<Ipv4Addr> = local_networks().into_iter().map(|(ip, _)| ip).collect();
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
