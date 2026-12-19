//! Finding the TVs: the search on every usable interface, the known devices and how they merge.

use super::*;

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
    let model = if model.eq_ignore_ascii_case(&name) {
        String::new()
    } else {
        model.to_string()
    };
    let key = if info.udn.is_empty() {
        info.location.clone()
    } else {
        info.udn.clone()
    };
    CastDevice {
        key,
        name,
        model,
        ip,
        info,
    }
}

/// How long a direct probe of a remembered TV may take.
pub(super) const PROBE_TIMEOUT: Duration = Duration::from_secs(2);

pub(super) fn fetch_device(
    location: &str,
    server: &str,
    ip: IpAddr,
    timeout: Duration,
) -> Option<CastDevice> {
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
pub(super) fn probe(tv: &KnownTv) -> Option<CastDevice> {
    let ip = host_ip(&tv.location)?;
    let device = fetch_device(&tv.location, "", IpAddr::V4(ip), PROBE_TIMEOUT)?;
    (device.info.udn == tv.udn).then_some(device)
}

/// Searches from `interfaces` and probes the remembered TVs at the same time (some TVs stop
/// answering the search while their renderer keeps working). Returns the TVs found and the updated
/// list of remembered ones.
pub fn discover(interfaces: &[Ipv4Addr], known: &[KnownTv]) -> (Vec<CastDevice>, Vec<KnownTv>) {
    if interfaces.is_empty() {
        return (Vec::new(), known.to_vec());
    }
    let (searched, probed) = std::thread::scope(|scope| {
        let probes: Vec<_> = known
            .iter()
            .map(|tv| scope.spawn(move || probe(tv)))
            .collect();
        let found = ssdp::discover(interfaces, Duration::from_secs(3));
        let searched: Vec<CastDevice> = std::thread::scope(|inner| {
            let fetches: Vec<_> = found
                .iter()
                .map(|d| {
                    inner.spawn(move || {
                        fetch_device(&d.location, &d.server, d.from, Duration::from_secs(4))
                    })
                })
                .collect();
            fetches
                .into_iter()
                .filter_map(|h| h.join().ok().flatten())
                .collect()
        });
        let probed: Vec<CastDevice> = probes
            .into_iter()
            .filter_map(|h| h.join().ok().flatten())
            .collect();
        (searched, probed)
    });
    merge_found(searched, probed, known)
}

/// Combines the search results, the probes of remembered TVs and the remembered list: the devices
/// to list (a probed TV counts only when the search did not find it) and the new remembered list
/// (every TV found first, most recent first, then the ones not found, capped).
pub fn merge_found(
    searched: Vec<CastDevice>,
    probed: Vec<CastDevice>,
    known: &[KnownTv],
) -> (Vec<CastDevice>, Vec<KnownTv>) {
    let mut devices: Vec<CastDevice> = Vec::new();
    for d in searched.into_iter().chain(probed) {
        if !devices.iter().any(|o| o.key == d.key) {
            devices.push(d);
        }
    }
    let mut list: Vec<KnownTv> = devices
        .iter()
        .filter(|d| !d.info.udn.is_empty())
        .map(|d| KnownTv {
            location: d.info.location.clone(),
            udn: d.info.udn.clone(),
            name: d.name.clone(),
        })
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
    /// Stable for the run: what menu entries refer to.
    pub id: u64,
    pub device: CastDevice,
    pub seen: Instant,
}

/// A device that misses one search (a lost datagram, a TV that was busy) stays listed this long.
pub const DEVICE_TTL: Duration = Duration::from_secs(11 * 60);

/// Folds a search result into the known devices: new ones get an id, known ones are refreshed, the
/// ones not seen for [`DEVICE_TTL`] drop out.
pub fn merge_devices(
    known: &mut Vec<KnownDevice>,
    found: Vec<CastDevice>,
    now: Instant,
    next_id: &mut u64,
) {
    for device in found {
        match known.iter_mut().find(|k| k.device.key == device.key) {
            Some(k) => {
                k.device = device;
                k.seen = now;
            }
            None => {
                known.push(KnownDevice {
                    id: *next_id,
                    device,
                    seen: now,
                });
                *next_id += 1;
            }
        }
    }
    known.retain(|k| now.saturating_duration_since(k.seen) <= DEVICE_TTL);
}

/// Starts a search on a worker thread unless one is running. Returns true when it started.
pub fn spawn_search(
    events: &Arc<Events>,
    searching: &Arc<AtomicBool>,
    known: Vec<KnownTv>,
) -> bool {
    if searching.swap(true, Ordering::SeqCst) {
        return false;
    }
    // The guard clears the flag on every path: a normal end, a panic, or a thread that never started
    // (the closure is dropped with it).
    let guard = SearchGuard(Arc::clone(searching));
    let events = Arc::clone(events);
    let spawned = std::thread::Builder::new()
        .name("lanterna-cast-search".into())
        .spawn(move || {
            let interfaces = search_addresses();
            log::info!("cast: searching for TVs from {interfaces:?}");
            let (devices, known) = discover(&interfaces, &known);
            log::info!(
                "cast: found {} TV(s): {:?}",
                devices.len(),
                devices.iter().map(|d| d.name.as_str()).collect::<Vec<_>>()
            );
            // The flag goes down first, so the list the main loop builds on this event is not "searching".
            drop(guard);
            events.push(CastEvent::Devices(devices, known));
        });
    if let Err(e) = spawned {
        log::warn!("cast: cannot start the search thread: {e}");
        return false;
    }
    true
}

/// Clears the "searching" flag when dropped.
pub(super) struct SearchGuard(Arc<AtomicBool>);

impl Drop for SearchGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}
