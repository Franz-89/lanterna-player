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
    let mut out = Vec::new();
    for a in adapters.iter().filter(|a| a.up && !a.loopback && !a.point_to_point && is_ethernet_name(&a.name)) {
        for ip in a.addresses.iter().filter(|ip| ip.is_private()) {
            if !out.contains(ip) {
                out.push(*ip);
            }
        }
    }
    out
}

/// `en0`, `en1`...: the names macOS gives to Ethernet, Wi-Fi, Thunderbolt and USB network adapters.
pub(super) fn is_ethernet_name(name: &str) -> bool {
    name.strip_prefix("en").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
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
        let raw = unsafe { (*entry.ifa_addr.cast::<libc::sockaddr_in>()).sin_addr.s_addr };
        let ip = Ipv4Addr::from(raw.to_ne_bytes());
        // SAFETY: `ifa_name` is a NUL-terminated string of the node.
        let name = unsafe { std::ffi::CStr::from_ptr(entry.ifa_name) }.to_string_lossy().into_owned();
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

// ---------------------------------------------------------------------------------------------
// TVs found on the network
// ---------------------------------------------------------------------------------------------

/// A renderer whose description was fetched.
#[derive(Debug, Clone, PartialEq)]
pub struct CastDevice {
    /// Identity across searches: the UDN, else the description URL.
    pub key: String,
    /// Name to show (`friendlyName`).
    pub name: String,
    /// Model, empty when it adds nothing to the name.
    pub model: String,
    pub ip: IpAddr,
    pub info: RendererInfo,
}

pub fn describe_device(info: RendererInfo, ip: IpAddr) -> CastDevice {
    let name = [&info.friendly_name, &info.model_name]
        .into_iter()
        .map(|s| s.trim())
        .find(|s| !s.is_empty())
        .map_or_else(|| ip.to_string(), str::to_string);
    let model = info.model_name.trim();
    let model = if model.eq_ignore_ascii_case(&name) { String::new() } else { model.to_string() };
    let key = if info.udn.is_empty() { info.location.clone() } else { info.udn.clone() };
    CastDevice { key, name, model, ip, info }
}

/// How long a direct probe of a remembered TV may take.
pub(super) const PROBE_TIMEOUT: Duration = Duration::from_secs(2);

pub(super) fn fetch_device(location: &str, server: &str, ip: IpAddr, timeout: Duration) -> Option<CastDevice> {
    match description::fetch(location, server, timeout) {
        Ok(info) => Some(describe_device(info, ip)),
        Err(e) => {
            log::warn!("cast: description of {location} failed: {e}");
            None
        }
    }
}

/// Host of an `http://host:port/...` URL when it is an IPv4 literal (None for a name or anything else).
pub(super) fn host_ip(location: &str) -> Option<Ipv4Addr> {
    let rest = location.split_once("://").map_or(location, |(_, r)| r);
    let host = rest.split(['/', ':']).next().unwrap_or("");
    host.parse().ok()
}

/// Asks a remembered TV for its description: it counts as found when it answers with the same UDN.
pub(super) fn probe(tv: &CoreKnownTv) -> Option<CastDevice> {
    let ip = host_ip(&tv.location)?;
    let device = fetch_device(&tv.location, "", IpAddr::V4(ip), PROBE_TIMEOUT)?;
    (device.info.udn == tv.udn).then_some(device)
}

/// Searches from `adapters` and probes the remembered TVs at the same time (some TVs stop answering
/// the search while their renderer keeps working). Returns the TVs found and the updated list of
/// remembered ones. Without adapters only the probes run.
pub fn discover(adapters: &[Ipv4Addr], known: &[CoreKnownTv]) -> (Vec<CastDevice>, Vec<CoreKnownTv>) {
    let (searched, probed) = std::thread::scope(|scope| {
        let probes: Vec<_> = known.iter().map(|tv| scope.spawn(move || probe(tv))).collect();
        let found = if adapters.is_empty() { Vec::new() } else { ssdp::discover(adapters, Duration::from_secs(3)) };
        let searched: Vec<CastDevice> = std::thread::scope(|inner| {
            let fetches: Vec<_> = found
                .iter()
                .map(|d| inner.spawn(move || fetch_device(&d.location, &d.server, d.from, Duration::from_secs(4))))
                .collect();
            fetches.into_iter().filter_map(|h| h.join().ok().flatten()).collect()
        });
        let probed: Vec<CastDevice> = probes.into_iter().filter_map(|h| h.join().ok().flatten()).collect();
        (searched, probed)
    });
    merge_found(searched, probed, known)
}

/// Combines the search results, the probes of remembered TVs and the remembered list: the devices to
/// list (a probed TV counts only when the search did not find it) and the new remembered list (every
/// TV found first, most recent first, then the ones not found, capped).
pub fn merge_found(searched: Vec<CastDevice>, probed: Vec<CastDevice>, known: &[CoreKnownTv]) -> (Vec<CastDevice>, Vec<CoreKnownTv>) {
    let mut devices: Vec<CastDevice> = Vec::new();
    for d in searched.into_iter().chain(probed) {
        if !devices.iter().any(|o| o.key == d.key) {
            devices.push(d);
        }
    }
    let mut list: Vec<CoreKnownTv> = devices
        .iter()
        .filter(|d| !d.info.udn.is_empty())
        .map(|d| CoreKnownTv { location: d.info.location.clone(), udn: d.info.udn.clone(), name: d.name.clone() })
        .collect();
    for tv in known {
        if !list.iter().any(|t| t.udn == tv.udn) {
            list.push(tv.clone());
        }
    }
    list.truncate(MAX_KNOWN_TVS);
    (devices, list)
}

/// A device seen recently.
#[derive(Debug, Clone)]
pub struct KnownDevice {
    /// Stable for the run: what the list refers to.
    pub id: u64,
    pub device: CastDevice,
    pub seen: Instant,
}

/// A device that misses one search (a lost datagram, a TV that was busy) stays listed this long.
pub const DEVICE_TTL: Duration = Duration::from_secs(11 * 60);

/// Folds a search result into the known devices: new ones get an id, known ones are refreshed, the
/// ones not seen for [`DEVICE_TTL`] drop out.
pub fn merge_devices(known: &mut Vec<KnownDevice>, found: Vec<CastDevice>, now: Instant, next_id: &mut u64) {
    for device in found {
        match known.iter_mut().find(|k| k.device.key == device.key) {
            Some(k) => {
                k.device = device;
                k.seen = now;
            }
            None => {
                known.push(KnownDevice { id: *next_id, device, seen: now });
                *next_id += 1;
            }
        }
    }
    known.retain(|k| now.saturating_duration_since(k.seen) <= DEVICE_TTL);
}

