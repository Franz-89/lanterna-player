//! TV casting, the parts that do not draw anything: which network interfaces to search from, the
//! list of TVs found, the start-up flow (encoders, controller) that runs on a worker thread, and
//! the pure decision logic of the cast mode (what a stream of TV events means for the window).
//!
//! Results from the worker threads travel to the main loop as [`CastEvent`]s through [`Events`];
//! `ui/cast_ui.rs` applies them.

use std::collections::VecDeque;
use std::net::{IpAddr, Ipv4Addr};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use gtk::glib;
use gtk::prelude::*;
use lanterna_core::Player;
use lanterna_core::cast::dlna::{CommandKind, DlnaError, description, ssdp};
use lanterna_core::cast::{
    CastController, CastError, CastListener, CastPrefs, CastSource, ControllerConfig, EncoderCaps,
    FfmpegObserver, Reason, Renderer, RendererInfo, TransportState, local_ip_towards,
};
use lanterna_core::settings::{KnownTv, MAX_KNOWN_TVS};

use crate::strings::Key;

// ---------------------------------------------------------------------------------------------
// Local network interfaces
// ---------------------------------------------------------------------------------------------

/// Name prefixes of interfaces that are never the home network: containers, virtual machines,
/// VPNs and overlay networks. The TV is not behind any of them.
const VIRTUAL_PREFIXES: [&str; 17] = [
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
}

fn is_virtual(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    VIRTUAL_PREFIXES.iter().any(|p| name.starts_with(p))
}

/// IPv4 addresses to search from: interfaces that are up, not loopback, not point-to-point, not
/// virtual, with an address in a private range (10/8, 172.16/12, 192.168/16).
pub fn usable_addresses(interfaces: &[Interface]) -> Vec<Ipv4Addr> {
    let mut out = Vec::new();
    for i in interfaces.iter().filter(|i| {
        i.up && !i.loopback && !i.point_to_point && !is_virtual(&i.name) && i.address.is_private()
    }) {
        if !out.contains(&i.address) {
            out.push(i.address);
        }
    }
    out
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
        out.push(Interface {
            name,
            up: flags & libc::IFF_UP != 0,
            loopback: flags & libc::IFF_LOOPBACK != 0,
            point_to_point: flags & libc::IFF_POINTOPOINT != 0,
            address: Ipv4Addr::from(u32::from_be(raw)),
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
fn is_executable(path: &Path) -> bool {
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
const PROBE_TIMEOUT: Duration = Duration::from_secs(2);

fn fetch_device(location: &str, server: &str, ip: IpAddr, timeout: Duration) -> Option<CastDevice> {
    match description::fetch(location, server, timeout) {
        Ok(info) => Some(describe_device(info, ip)),
        Err(e) => {
            log::warn!("cast: description of {location} failed: {e}");
            None
        }
    }
}

/// Host of an `http://host:port/...` URL when it is an IPv4 literal (None for a name or anything else).
fn host_ip(location: &str) -> Option<Ipv4Addr> {
    let rest = location.split_once("://").map_or(location, |(_, r)| r);
    let host = rest.split(['/', ':']).next().unwrap_or("");
    host.parse().ok()
}

/// Asks a remembered TV for its description: it counts as found when it answers with the same UDN.
fn probe(tv: &KnownTv) -> Option<CastDevice> {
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
struct SearchGuard(Arc<AtomicBool>);

impl Drop for SearchGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

// ---------------------------------------------------------------------------------------------
// Events from the worker threads to the main loop
// ---------------------------------------------------------------------------------------------

/// Why a start (or a re-cast) did not happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The file needs a conversion and there is no encoder for it.
    NoEncoder,
    /// The file needs a conversion and ffmpeg is not installed.
    NoFfmpeg,
    Other,
}

/// What the TV reported, with the session it belongs to.
#[derive(Debug, Clone, PartialEq)]
pub enum Tv {
    State(TransportState),
    Position(Option<f64>, Option<f64>),
    Loaded,
    Error(CommandKind),
    SubtitleUnavailable,
    NoConnection,
}

#[derive(Debug, Clone)]
pub enum CastEvent {
    /// A search finished: the TVs found and the updated list of remembered ones, to store in the settings.
    Devices(Vec<CastDevice>, Vec<KnownTv>),
    /// The TV was told to load the file (also after a re-cast).
    Started {
        id: u64,
        reasons: Vec<Reason>,
    },
    /// The TV's volume, read after the load went out.
    Volume {
        id: u64,
        volume: u8,
    },
    Failed {
        id: u64,
        failure: Failure,
    },
    Tv {
        id: u64,
        event: Tv,
    },
    /// The stop requested by the user went out; `position` is where the TV was.
    Stopped {
        id: u64,
        position: Option<f64>,
    },
}

/// True when `new` is a TV position that makes the queued position `last` of the same session out of date.
pub fn replaces_position(new: &CastEvent, last: &CastEvent) -> bool {
    matches!((new, last), (CastEvent::Tv { id: a, event: Tv::Position(..) }, CastEvent::Tv { id: b, event: Tv::Position(..) }) if a == b)
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The queue between the worker threads and the GLib main loop: events are kept in order (only the
/// newest position of a session is kept) and the main loop is woken once for a burst.
#[derive(Default)]
pub struct Events {
    queue: Mutex<VecDeque<CastEvent>>,
    /// A wake-up is already on its way to the main loop.
    pending: AtomicBool,
}

type Sink = std::rc::Rc<dyn Fn(CastEvent)>;

thread_local! {
    /// What the main thread does with an event.
    static SINK: std::cell::RefCell<Option<Sink>> = const { std::cell::RefCell::new(None) };
}

/// Sets what the main thread does with the events (call on the main thread, once).
pub fn set_sink(handler: impl Fn(CastEvent) + 'static) {
    SINK.with(|s| *s.borrow_mut() = Some(std::rc::Rc::new(handler)));
}

impl Events {
    pub fn new() -> Arc<Events> {
        Arc::new(Events::default())
    }

    /// Queues an event from any thread; the sink runs on the main loop, never inside this call.
    pub fn push(self: &Arc<Self>, event: CastEvent) {
        {
            let mut queue = lock(&self.queue);
            match queue.back_mut() {
                Some(last) if replaces_position(&event, last) => *last = event,
                _ => queue.push_back(event),
            }
        }
        if !self.pending.swap(true, Ordering::SeqCst) {
            let me = Arc::clone(self);
            glib::idle_add_once(move || me.deliver());
        }
    }

    fn deliver(&self) {
        self.pending.store(false, Ordering::SeqCst);
        // Without a sink yet the events stay queued: the next push delivers them too.
        let Some(sink) = SINK.with(|s| s.borrow().clone()) else {
            return;
        };
        let events: Vec<CastEvent> = lock(&self.queue).drain(..).collect();
        for event in events {
            sink(event);
        }
    }
}

/// Controller of the running session, filled by the worker once connected.
pub type ControllerSlot = Arc<Mutex<Option<Arc<CastController>>>>;

fn take_controller(slot: &ControllerSlot) -> Option<Arc<CastController>> {
    lock(slot).take()
}

pub fn controller_of(slot: &ControllerSlot) -> Option<Arc<CastController>> {
    lock(slot).clone()
}

/// Forwards the controller's events to the main loop.
struct Relay {
    id: u64,
    events: Arc<Events>,
}

impl Relay {
    fn send(&self, event: Tv) {
        self.events.push(CastEvent::Tv { id: self.id, event });
    }
}

impl CastListener for Relay {
    fn state(&self, state: TransportState) {
        log::debug!("cast: TV state {state:?}");
        self.send(Tv::State(state));
    }
    fn position(&self, track_time: Option<f64>, duration: Option<f64>) {
        self.send(Tv::Position(track_time, duration));
    }
    fn loaded(&self) {
        log::info!("cast: the TV is playing the item");
        self.send(Tv::Loaded);
    }
    fn error(&self, kind: CommandKind, error: DlnaError) {
        log::warn!("cast: TV command {kind:?} failed: {error}");
        self.send(Tv::Error(kind));
    }
    fn subtitle_unavailable(&self, reason: String) {
        log::warn!("cast: subtitle unavailable: {reason}");
        self.send(Tv::SubtitleUnavailable);
    }
    fn no_connection(&self) {
        log::warn!("cast: the TV made no request to the server");
        self.send(Tv::NoConnection);
    }
}

/// What a failed cast means to the user. Without ffmpeg a missing encoder is the real reason.
fn failure_of(error: &CastError, ffmpeg_missing: bool) -> Failure {
    match error {
        CastError::NoEncoder if ffmpeg_missing => Failure::NoFfmpeg,
        CastError::NoEncoder => Failure::NoEncoder,
        _ => Failure::Other,
    }
}

/// Everything a worker needs to start (or restart) the cast of the current file.
pub struct CastJob {
    pub id: u64,
    pub device: CastDevice,
    /// The ffmpeg to use; `None` when none is installed.
    pub ffmpeg: Option<PathBuf>,
    pub encoders: Arc<OnceLock<EncoderCaps>>,
    pub burn_filter: Arc<OnceLock<bool>>,
    pub player: Option<Arc<Player>>,
    pub path: PathBuf,
    pub title: String,
    pub start_at: f64,
    pub prefs: CastPrefs,
    pub events: Arc<Events>,
    pub slot: ControllerSlot,
    pub cancel: Arc<AtomicBool>,
}

impl CastJob {
    fn push(&self, event: CastEvent) {
        self.events.push(event);
    }

    fn fail(&self, failure: Failure) {
        self.push(CastEvent::Failed {
            id: self.id,
            failure,
        });
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    fn failure_of(&self, error: &CastError) -> Failure {
        failure_of(error, self.ffmpeg.is_none())
    }
}

/// Runs a start on a worker thread: encoders, controller, then the cast of the file.
pub fn spawn_start(job: CastJob, recasts: Arc<Recasts>) {
    let events = Arc::clone(&job.events);
    let id = job.id;
    let spawned = std::thread::Builder::new()
        .name("lanterna-cast".into())
        .spawn(move || run_start(&job, &recasts));
    if let Err(e) = spawned {
        log::warn!("cast: cannot start the worker: {e}");
        events.push(CastEvent::Failed {
            id,
            failure: Failure::Other,
        });
    }
}

/// Serializes the casts of one session: one runs at a time, and a request that comes while another
/// is under way (or while the controller is still connecting) replaces the one waiting, so the
/// latest choice of tracks wins and the TV is never loaded out of order.
#[derive(Default)]
pub struct Recasts {
    inner: Mutex<RecastsInner>,
}

#[derive(Default)]
struct RecastsInner {
    pending: Option<CastJob>,
    running: bool,
}

impl Recasts {
    pub fn new() -> Arc<Recasts> {
        Arc::new(Recasts::default())
    }

    fn lock(&self) -> MutexGuard<'_, RecastsInner> {
        lock(&self.inner)
    }

    /// Casts the file again with the choices of `job` (another audio or subtitle track).
    pub fn request(self: &Arc<Self>, job: CastJob) {
        let mut inner = self.lock();
        let connected = controller_of(&job.slot).is_some();
        inner.pending = Some(job);
        if inner.running || !connected {
            // Running: it takes this one when it is done. Connecting: the start takes it.
            return;
        }
        inner.running = true;
        drop(inner);
        let me = Arc::clone(self);
        if let Err(e) = std::thread::Builder::new()
            .name("lanterna-cast".into())
            .spawn(move || me.drain())
        {
            log::warn!("cast: cannot start the worker: {e}");
            let mut inner = self.lock();
            inner.running = false;
            if let Some(job) = inner.pending.take() {
                job.fail(Failure::Other);
            }
        }
    }

    /// The start is about to cast: takes the request that came meanwhile, if any, and marks a cast as running.
    fn begin(&self) -> Option<CastJob> {
        let mut inner = self.lock();
        inner.running = true;
        inner.pending.take()
    }

    /// Casts the waiting requests, one after the other, until none is left.
    fn drain(&self) {
        loop {
            let job = {
                let mut inner = self.lock();
                match inner.pending.take() {
                    Some(job) if !job.cancelled() => job,
                    _ => {
                        inner.pending = None;
                        inner.running = false;
                        return;
                    }
                }
            };
            let Some(controller) = controller_of(&job.slot) else {
                self.lock().running = false;
                return;
            };
            cast_current(&job, &controller);
        }
    }
}

/// Whether this ffmpeg lists the `subtitles` filter in `-filters`.
fn has_subtitles_filter(ffmpeg: &Path) -> bool {
    std::process::Command::new(ffmpeg)
        .args(["-hide_banner", "-filters"])
        .stdin(std::process::Stdio::null())
        .output()
        .is_ok_and(|out| {
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .any(|l| l.split_whitespace().nth(1) == Some("subtitles"))
        })
}

fn run_start(job: &CastJob, recasts: &Recasts) {
    if job.cancelled() {
        return;
    }
    let ffmpeg = job
        .ffmpeg
        .clone()
        .unwrap_or_else(|| PathBuf::from("ffmpeg"));
    let encoders = *job.encoders.get_or_init(|| match &job.ffmpeg {
        Some(path) => EncoderCaps::probe(path),
        None => EncoderCaps::default(),
    });
    let burn = *job
        .burn_filter
        .get_or_init(|| job.ffmpeg.as_deref().is_some_and(has_subtitles_filter));
    log::info!(
        "cast: ffmpeg {:?}, subtitles filter {burn}, encoders {:?}",
        job.ffmpeg.as_deref().map(Path::display),
        encoders
    );
    let mut config = ControllerConfig::new(ffmpeg);
    config.encoders = encoders;
    config.on_ffmpeg = Some(FfmpegObserver(Arc::new(|info| {
        // The transcoder logs the command line itself at INFO.
        log::debug!(
            "cast: ffmpeg ({:?}) from {:.2} s: {}",
            info.pipeline,
            info.start,
            info.command_line
        );
    })));
    let listener = Arc::new(Relay {
        id: job.id,
        events: Arc::clone(&job.events),
    });
    let controller =
        match CastController::connect(Renderer::new(job.device.info.clone()), config, listener) {
            Ok(c) => Arc::new(c),
            Err(e) => {
                log::warn!("cast: cannot connect to {}: {e}", job.device.name);
                if job.cancelled() {
                    return;
                }
                return job.fail(job.failure_of(&e));
            }
        };
    *lock(&job.slot) = Some(Arc::clone(&controller));
    if job.cancelled() {
        take_controller(&job.slot);
        controller.disconnect();
        return;
    }
    // A track change made while connecting counts: its choices are the latest.
    match recasts.begin() {
        Some(newer) => cast_current(&newer, &controller),
        None => cast_current(job, &controller),
    }
    recasts.drain();
}

fn cast_current(job: &CastJob, controller: &CastController) {
    if job.cancelled() {
        return;
    }
    let Some(player) = &job.player else {
        return job.fail(Failure::Other);
    };
    let media = match player.cast_media() {
        Ok(m) => m,
        Err(e) => {
            log::warn!("cast: cannot describe the file: {e}");
            return job.fail(Failure::Other);
        }
    };
    let source = CastSource {
        path: job.path.clone(),
        title: job.title.clone(),
        cover: None,
        start_at: job.start_at,
    };
    // Printing subtitles into the video needs the `subtitles` filter (libass): without it the plain
    // conversion is used, as when no encoder exists.
    let mut prefs = job.prefs.clone();
    if !job.burn_filter.get().copied().unwrap_or(true) {
        prefs.keep_sub_style = false;
    }
    match controller.cast(&media, source, &prefs) {
        Ok(plan) => {
            log::info!(
                "cast: plan {:?}, video {:?}, audio {:?}, subtitles {:?}, reasons {:?}",
                plan.mode,
                plan.video,
                plan.audio,
                plan.subtitles,
                plan.reasons
            );
            if job.cancelled() {
                // Stopped while the TV was loading: do not leave it playing.
                let _ = controller.stop();
                return;
            }
            // Before anything slow: the TV may already be reporting that it plays.
            job.push(CastEvent::Started {
                id: job.id,
                reasons: plan.reasons,
            });
            if let Ok(volume) = controller.session().renderer().volume() {
                job.push(CastEvent::Volume { id: job.id, volume });
            }
        }
        Err(e) => {
            log::warn!("cast: cannot cast the file: {e}");
            if !job.cancelled() {
                job.fail(job.failure_of(&e));
            }
        }
    }
}

/// Stops the TV and closes the controller on a worker thread. With `report`, tells the main loop
/// where the TV was as soon as the stop went out.
pub fn stop_in_background(
    controller: Option<Arc<CastController>>,
    events: &Arc<Events>,
    id: u64,
    report: bool,
) {
    let events = Arc::clone(events);
    let ticket = StopTicket::new();
    // If the thread cannot start, the controller must not be dropped here (on the main thread, where
    // closing it could block): this extra reference keeps it alive for good, a small leak in a case
    // that only happens when the process is out of threads.
    let keep = controller.clone();
    let spawned = std::thread::Builder::new()
        .name("lanterna-cast-stop".into())
        .spawn(move || {
            let _ticket = ticket;
            let position = controller.as_ref().and_then(|c| c.stop());
            if report {
                events.push(CastEvent::Stopped { id, position });
            }
            if let Some(c) = controller {
                c.disconnect();
            }
        });
    if let Err(e) = spawned {
        log::warn!("cast: cannot start the stop thread: {e}");
        std::mem::forget(keep);
    }
}

/// Stops being counted as a stop in flight when dropped.
struct StopTicket;

/// Stops started by `stop_in_background` that have not finished.
static STOPS_IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);

impl StopTicket {
    fn new() -> StopTicket {
        STOPS_IN_FLIGHT.fetch_add(1, Ordering::SeqCst);
        StopTicket
    }
}

impl Drop for StopTicket {
    fn drop(&mut self) {
        STOPS_IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Waits at most `limit` for the stops already under way (an earlier stop by the user): for exit.
pub fn wait_for_stops(limit: Duration) {
    let end = Instant::now() + limit;
    while STOPS_IN_FLIGHT.load(Ordering::SeqCst) > 0 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Closes the controller (which stops the TV, within 3 s) and waits at most `limit`: for exit.
pub fn disconnect_within(controller: Arc<CastController>, limit: Duration) {
    let (tx, rx) = channel();
    let ticket = StopTicket::new();
    // Not dropped on this thread if the worker cannot start (see `stop_in_background`).
    let keep = Arc::clone(&controller);
    let spawned = std::thread::Builder::new()
        .name("lanterna-cast-stop".into())
        .spawn(move || {
            let _ticket = ticket;
            controller.disconnect();
            let _ = tx.send(());
        });
    match spawned {
        Ok(_) => {
            let _ = rx.recv_timeout(limit);
        }
        Err(e) => {
            log::warn!("cast: cannot start the stop thread: {e}");
            std::mem::forget(keep);
        }
    }
}

/// Removes the controller of a session from its slot, for the code that ends the session.
pub fn release_controller(slot: &ControllerSlot) -> Option<Arc<CastController>> {
    take_controller(slot)
}

// ---------------------------------------------------------------------------------------------
// No sleep while casting
// ---------------------------------------------------------------------------------------------

/// Keeps the computer from suspending (the screen may still blank: the local playback is paused
/// while the TV plays) for as long as it lives. A `SUSPEND` inhibitor of the application, like
/// the one `inhibit.rs` holds while a file plays here.
pub struct SleepGuard {
    app: Option<gtk::Application>,
    cookie: u32,
}

impl SleepGuard {
    pub fn new(app: Option<gtk::Application>, window: Option<&gtk::Window>) -> SleepGuard {
        let cookie = app.as_ref().map_or(0, |app| {
            app.inhibit(
                window,
                gtk::ApplicationInhibitFlags::SUSPEND,
                Some("Casting to a TV"),
            )
        });
        if app.is_some() && cookie == 0 {
            log::warn!("cast: the session refused to inhibit suspend");
        }
        SleepGuard { app, cookie }
    }
}

impl Drop for SleepGuard {
    fn drop(&mut self) {
        if let (Some(app), true) = (&self.app, self.cookie != 0) {
            app.uninhibit(self.cookie);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The cast mode as a state machine (pure)
// ---------------------------------------------------------------------------------------------

/// The TV shows nothing yet this long after the load: tell the user to accept the connection.
pub const ACCEPT_HINT_AFTER: Duration = Duration::from_secs(4);
/// A stop that is not the end of the file counts after it lasted this long (seeks may pass through it).
pub const STOP_DEBOUNCE: Duration = Duration::from_secs(2);
/// A stop this close to the end is the end of the file.
pub const END_MARGIN_SECS: f64 = 5.0;
/// Poll errors (each one already means several failed polls) after which the TV counts as lost.
pub const POLL_ERRORS_TO_LOSE: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Connecting,
    Waiting,
    Playing,
    Paused,
    Error,
}

impl Phase {
    /// The word shown after "Casting to <TV>".
    pub fn key(self) -> Key {
        match self {
            Phase::Connecting => Key::CastStateConnecting,
            Phase::Waiting => Key::CastStateWaiting,
            Phase::Playing => Key::CastStatePlaying,
            Phase::Paused => Key::CastStatePaused,
            Phase::Error => Key::CastStateError,
        }
    }
}

/// Why the window stops being a remote control by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leave {
    /// The TV reached the end of the file.
    Ended,
    /// Playback was stopped on the TV (its remote control), away from the end.
    StoppedOnTv,
    /// The TV stopped answering.
    Lost,
    /// The TV refused the file.
    LoadFailed,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// A message for the screen.
    Hint(Key),
    /// A command of the user did not reach the TV.
    CommandFailed,
    Leave(Leave),
}

#[derive(Debug, Clone)]
pub struct Machine {
    phase: Phase,
    position: f64,
    duration: Option<f64>,
    saw_playing: bool,
    /// A load is under way: a stop in this time is the load's own.
    reloading: bool,
    waiting_since: Option<Instant>,
    accept_hint_shown: bool,
    stopped_since: Option<Instant>,
    poll_errors: u32,
    done: bool,
}

impl Machine {
    /// `position` and `duration` are the local ones, shown until the TV reports its own.
    pub fn new(position: f64, duration: f64) -> Machine {
        Machine {
            phase: Phase::Connecting,
            position,
            duration: (duration > 0.0).then_some(duration),
            saw_playing: false,
            reloading: true,
            waiting_since: None,
            accept_hint_shown: false,
            stopped_since: None,
            poll_errors: 0,
            done: false,
        }
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn position(&self) -> f64 {
        self.position
    }

    pub fn duration(&self) -> Option<f64> {
        self.duration
    }

    /// Shows a position the user just asked for, until the TV reports its own.
    pub fn set_position(&mut self, position: f64) {
        self.position = position;
    }

    /// The TV was told to load the file (the first time): waits for it to play. When it already
    /// reported that it plays (its reports can come before this one), nothing is undone.
    pub fn started(&mut self, now: Instant) {
        if self.saw_playing {
            return;
        }
        if self.phase == Phase::Connecting {
            self.phase = Phase::Waiting;
        }
        self.waiting_since = Some(now);
    }

    /// A new load is requested (another audio or subtitle track): the TV stops and loads again,
    /// and the machine waits for it to play.
    pub fn reload(&mut self, now: Instant) {
        self.phase = Phase::Waiting;
        self.saw_playing = false;
        self.reloading = true;
        self.waiting_since = Some(now);
        self.accept_hint_shown = false;
        self.stopped_since = None;
        self.poll_errors = 0;
    }

    fn near_end(&self) -> bool {
        self.duration
            .is_some_and(|d| d > 0.0 && self.position >= d - END_MARGIN_SECS)
    }

    fn leave(&mut self, why: Leave) -> Vec<Effect> {
        self.done = true;
        vec![Effect::Leave(why)]
    }

    pub fn on_tv(&mut self, event: Tv, now: Instant) -> Vec<Effect> {
        if self.done {
            return Vec::new();
        }
        match event {
            Tv::State(state) => {
                self.poll_errors = 0;
                match state {
                    TransportState::Playing | TransportState::Paused => {
                        self.phase = if state == TransportState::Playing {
                            Phase::Playing
                        } else {
                            Phase::Paused
                        };
                        self.saw_playing = true;
                        self.reloading = false;
                        self.waiting_since = None;
                        self.stopped_since = None;
                    }
                    TransportState::Transitioning => {
                        self.stopped_since = None;
                        if self.phase != Phase::Error {
                            self.phase = Phase::Waiting;
                        }
                        if !self.saw_playing {
                            self.waiting_since.get_or_insert(now);
                        }
                    }
                    TransportState::Stopped | TransportState::NoMedia => {
                        if self.reloading || !self.saw_playing {
                            return Vec::new();
                        }
                        if self.near_end() {
                            return self.leave(Leave::Ended);
                        }
                        self.stopped_since.get_or_insert(now);
                    }
                    TransportState::Other(_) => {}
                }
                Vec::new()
            }
            Tv::Position(time, duration) => {
                self.poll_errors = 0;
                if let Some(t) = time {
                    self.position = t.max(0.0);
                }
                if let Some(d) = duration.filter(|d| *d > 0.0) {
                    self.duration = Some(d);
                }
                Vec::new()
            }
            Tv::Loaded => {
                self.phase = Phase::Playing;
                self.saw_playing = true;
                self.reloading = false;
                self.waiting_since = None;
                Vec::new()
            }
            Tv::Error(CommandKind::Poll) => {
                self.poll_errors += 1;
                if self.poll_errors >= POLL_ERRORS_TO_LOSE {
                    self.leave(Leave::Lost)
                } else {
                    Vec::new()
                }
            }
            Tv::Error(CommandKind::Load) => self.leave(Leave::LoadFailed),
            Tv::Error(CommandKind::Play | CommandKind::Pause | CommandKind::Seek) => {
                vec![Effect::CommandFailed]
            }
            Tv::Error(CommandKind::Stop | CommandKind::SetVolume) => Vec::new(),
            Tv::SubtitleUnavailable => vec![Effect::Hint(Key::CastSubtitleUnavailable)],
            Tv::NoConnection => {
                if !self.saw_playing {
                    self.phase = Phase::Error;
                }
                vec![Effect::Hint(Key::CastHintNoConnection)]
            }
        }
    }

    /// Called about once a second while casting.
    pub fn tick(&mut self, now: Instant) -> Vec<Effect> {
        if self.done {
            return Vec::new();
        }
        if !self.saw_playing
            && !self.accept_hint_shown
            && self
                .waiting_since
                .is_some_and(|t| now.saturating_duration_since(t) >= ACCEPT_HINT_AFTER)
        {
            self.accept_hint_shown = true;
            return vec![Effect::Hint(Key::CastHintAccept)];
        }
        if self
            .stopped_since
            .is_some_and(|t| now.saturating_duration_since(t) >= STOP_DEBOUNCE)
        {
            return self.leave(Leave::StoppedOnTv);
        }
        Vec::new()
    }
}

/// The notice about colors for a plan whose HDR is turned into SDR in a lossy way.
pub fn plan_notice(reasons: &[Reason]) -> Option<Key> {
    reasons
        .iter()
        .any(|r| matches!(r, Reason::HdrToneMapClipped(_) | Reason::HdrToneMapFlat(_)))
        .then_some(Key::CastColorsDiffer)
}

// ---------------------------------------------------------------------------------------------
// State kept by the application
// ---------------------------------------------------------------------------------------------

/// The cast mode of the window: one TV, one file.
pub struct Active {
    pub id: u64,
    pub device: CastDevice,
    /// The file being cast.
    pub path: PathBuf,
    pub slot: ControllerSlot,
    pub cancel: Arc<AtomicBool>,
    pub machine: Machine,
    /// Volume of the TV as shown on the bar, 0 to 100.
    pub volume: f64,
    /// The volume before muting, when muted from the window.
    pub muted_from: Option<f64>,
    /// A stop requested by the user is under way.
    pub leaving: bool,
    /// The TV was told to load the file at least once (a later failure is a re-cast failing).
    pub started_once: bool,
    /// The local playback was paused when the cast began (restored when it ends without the TV playing).
    pub was_paused: bool,
    /// The casts of this session, one at a time.
    pub recasts: Arc<Recasts>,
    _sleep: SleepGuard,
}

impl Active {
    pub fn new(
        id: u64,
        device: CastDevice,
        path: PathBuf,
        machine: Machine,
        volume: f64,
        was_paused: bool,
        sleep: SleepGuard,
    ) -> Active {
        Active {
            id,
            device,
            path,
            slot: Arc::new(Mutex::new(None)),
            cancel: Arc::new(AtomicBool::new(false)),
            machine,
            volume,
            muted_from: None,
            leaving: false,
            started_once: false,
            was_paused,
            recasts: Recasts::new(),
            _sleep: sleep,
        }
    }
}

/// Everything casting keeps in the application.
pub struct CastState {
    pub devices: Vec<KnownDevice>,
    pub next_device_id: u64,
    pub next_session: u64,
    pub searching: Arc<AtomicBool>,
    pub encoders: Arc<OnceLock<EncoderCaps>>,
    /// Whether ffmpeg has the `subtitles` filter (libass), known after the first probe.
    pub burn_filter: Arc<OnceLock<bool>>,
    /// Keep the look of ASS subtitles by burning them in (a menu choice, kept for the session).
    pub keep_sub_style: bool,
    pub active: Option<Active>,
    /// When the last search started.
    pub last_search: Option<Instant>,
    /// The application is closing: nothing starts again.
    pub closed: bool,
    /// The timers of the cast mode: the periodic search and the debounced re-cast.
    pub search_timer: Option<glib::SourceId>,
    pub recast_timer: Option<glib::SourceId>,
}

impl CastState {
    pub fn new() -> CastState {
        CastState {
            devices: Vec::new(),
            next_device_id: 1,
            next_session: 1,
            searching: Arc::new(AtomicBool::new(false)),
            encoders: Arc::new(OnceLock::new()),
            burn_filter: Arc::new(OnceLock::new()),
            keep_sub_style: false,
            active: None,
            last_search: None,
            closed: false,
            search_timer: None,
            recast_timer: None,
        }
    }

    pub fn is_searching(&self) -> bool {
        self.searching.load(Ordering::SeqCst)
    }
}

// ---------------------------------------------------------------------------------------------
// Media keys while casting
// ---------------------------------------------------------------------------------------------

/// What a media-key request (MPRIS) asks of the player.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MediaKey {
    Play,
    Pause,
    PlayPause,
    Stop,
    /// Jump by this many seconds.
    SeekBy(f64),
    /// Jump to this position.
    SeekTo(f64),
    Next,
    Previous,
}

type Remote = std::rc::Rc<dyn Fn(MediaKey) -> bool>;

thread_local! {
    /// The window's answer to media keys: true when it took the key (the TV is the player).
    static REMOTE: std::cell::RefCell<Option<Remote>> = const { std::cell::RefCell::new(None) };
}

/// Sets how the window handles media keys while casting (call on the main thread, once).
pub fn set_remote(handler: impl Fn(MediaKey) -> bool + 'static) {
    REMOTE.with(|r| *r.borrow_mut() = Some(std::rc::Rc::new(handler)));
}

/// Offers a media key to the cast mode. True when it was handled (the caller does nothing more);
/// false when not casting, or when the key is not one the TV takes (next and previous).
pub fn route_media_key(key: MediaKey) -> bool {
    let handler = REMOTE.with(|r| r.borrow().clone());
    handler.is_some_and(|h| h(key))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn iface(name: &str, up: bool, address: &str) -> Interface {
        Interface {
            name: name.into(),
            up,
            loopback: false,
            point_to_point: false,
            address: address.parse().unwrap(),
        }
    }

    fn ip(s: &str) -> Ipv4Addr {
        s.parse().unwrap()
    }

    #[test]
    fn interfaces_keep_real_lan_ones_only() {
        let mut lo = iface("lo", true, "127.0.0.1");
        lo.loopback = true;
        let mut vpn = iface("ppp0", true, "10.8.0.2");
        vpn.point_to_point = true;
        let all = [
            iface("enp3s0", true, "192.168.1.20"),
            iface("wlp2s0", true, "10.0.0.7"),
            iface("enp4s0", false, "192.168.5.5"),
            lo,
            vpn,
            iface("docker0", true, "172.17.0.1"),
            iface("br-1a2b3c", true, "172.18.0.1"),
            iface("virbr0", true, "192.168.122.1"),
            iface("veth12", true, "172.19.0.1"),
            iface("tailscale0", true, "100.64.0.1"),
            iface("wg0", true, "10.9.0.1"),
            iface("tun0", true, "10.10.0.1"),
            iface("enp3s0", true, "192.168.1.20"),
        ];
        assert_eq!(
            usable_addresses(&all),
            vec![ip("192.168.1.20"), ip("10.0.0.7")]
        );
    }

    #[test]
    fn only_private_ranges_are_searched() {
        let all = [
            iface("eth0", true, "8.8.8.8"),
            iface("eth1", true, "169.254.3.4"),
            iface("eth2", true, "172.16.5.1"),
            iface("eth3", true, "172.32.0.1"),
            iface("eth4", true, "192.168.0.9"),
            iface("eth5", true, "10.255.0.1"),
        ];
        assert_eq!(
            usable_addresses(&all),
            vec![ip("172.16.5.1"), ip("192.168.0.9"), ip("10.255.0.1")]
        );
    }

    #[test]
    fn virtual_names_are_recognised_whatever_the_case() {
        for name in [
            "docker0",
            "br-ab12",
            "virbr1",
            "vethabc",
            "vnet3",
            "tun0",
            "tap1",
            "wg0",
            "tailscale0",
            "zt5u4abc",
            "vmnet8",
            "vboxnet0",
            "lxcbr0",
            "lxdbr0",
            "podman1",
            "cni0",
            "flannel.1",
            "DOCKER0",
        ] {
            assert!(is_virtual(name), "{name}");
        }
        for name in [
            "eth0", "enp3s0", "wlan0", "wlp2s0", "br0", "bond0", "eno1", "enx0123",
        ] {
            assert!(!is_virtual(name), "{name}");
        }
    }

    #[test]
    fn this_computer_lists_its_interfaces_without_failing() {
        let all = local_interfaces();
        println!("{all:#?}");
        println!("usable: {:?}", usable_addresses(&all));
        assert!(
            all.iter().any(|i| i.loopback),
            "the loopback interface is there"
        );
    }

    fn scratch(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("lanterna-ffmpeg-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn make(dir: &Path, name: &str, mode: u32) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, b"#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        path
    }

    #[test]
    fn ffmpeg_beside_the_program_wins_over_the_path() {
        let root = scratch("order");
        let (beside, bin, other) = (root.join("app"), root.join("bin"), root.join("other"));
        for d in [&beside, &bin, &other] {
            std::fs::create_dir_all(d).unwrap();
        }
        let near = make(&beside, "ffmpeg", 0o755);
        let on_path = make(&bin, "ffmpeg", 0o755);
        let path_var = std::env::join_paths([&other, &bin]).unwrap();
        assert_eq!(pick_ffmpeg(Some(&beside), Some(&path_var)), Some(near));
        assert_eq!(pick_ffmpeg(Some(&other), Some(&path_var)), Some(on_path));
        assert_eq!(pick_ffmpeg(None, Some(&path_var)), Some(bin.join("ffmpeg")));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_missing_or_not_runnable_ffmpeg_is_none() {
        let root = scratch("none");
        make(&root, "ffmpeg", 0o644);
        let path_var = std::env::join_paths([&root]).unwrap();
        assert_eq!(
            pick_ffmpeg(Some(&root), Some(&path_var)),
            None,
            "not executable"
        );
        assert_eq!(pick_ffmpeg(Some(&root.join("nowhere")), None), None);
        assert_eq!(pick_ffmpeg(None, None), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn no_encoder_without_ffmpeg_says_so() {
        assert_eq!(failure_of(&CastError::NoEncoder, true), Failure::NoFfmpeg);
        assert_eq!(failure_of(&CastError::NoEncoder, false), Failure::NoEncoder);
    }

    fn device(key: &str, name: &str) -> CastDevice {
        let info = RendererInfo {
            location: format!("http://192.168.1.9/{key}"),
            server: String::new(),
            friendly_name: name.into(),
            manufacturer: String::new(),
            model_name: "OLED55C31LA".into(),
            model_number: String::new(),
            model_description: String::new(),
            udn: key.into(),
            url_base: None,
            av_transport: lanterna_core::cast::dlna::ServiceInfo {
                service_type: String::new(),
                control_url: String::new(),
            },
            rendering_control: None,
            connection_manager: None,
        };
        describe_device(info, "192.168.1.9".parse().unwrap())
    }

    #[test]
    fn device_names_and_models() {
        let d = device("uuid:1", "[LG] webOS TV");
        assert_eq!(
            (d.name.as_str(), d.model.as_str(), d.key.as_str()),
            ("[LG] webOS TV", "OLED55C31LA", "uuid:1")
        );
        let d = device("uuid:2", "OLED55C31LA");
        assert_eq!(d.model, "", "the model is not repeated");
        let d = device("uuid:3", "  ");
        assert_eq!(d.name, "OLED55C31LA");
    }

    #[test]
    fn devices_merge_by_identity_and_expire() {
        let t0 = Instant::now();
        let mut known = Vec::new();
        let mut next = 1;
        merge_devices(
            &mut known,
            vec![device("a", "TV A"), device("b", "TV B")],
            t0,
            &mut next,
        );
        assert_eq!(known.iter().map(|k| k.id).collect::<Vec<_>>(), vec![1, 2]);
        // A is seen again (renamed), B is missed once: both stay, ids are stable.
        merge_devices(
            &mut known,
            vec![device("a", "TV A2")],
            t0 + Duration::from_secs(300),
            &mut next,
        );
        assert_eq!(known.len(), 2);
        assert_eq!((known[0].id, known[0].device.name.as_str()), (1, "TV A2"));
        // B is not seen for longer than the TTL: gone. A new TV gets a new id.
        merge_devices(
            &mut known,
            vec![device("c", "TV C"), device("a", "TV A2")],
            t0 + Duration::from_secs(800),
            &mut next,
        );
        let ids: Vec<_> = known
            .iter()
            .map(|k| (k.id, k.device.key.as_str()))
            .collect();
        assert_eq!(ids, vec![(1, "a"), (3, "c")]);
        merge_devices(
            &mut known,
            Vec::new(),
            t0 + Duration::from_secs(800 + 700),
            &mut next,
        );
        assert!(known.is_empty());
    }

    fn found(udn: &str, name: &str, location: &str) -> CastDevice {
        let mut d = device(udn, name);
        d.info.udn = udn.into();
        d.info.location = location.into();
        d
    }

    fn tv(udn: &str, location: &str) -> KnownTv {
        KnownTv {
            location: location.into(),
            udn: udn.into(),
            name: udn.into(),
        }
    }

    #[test]
    fn a_tv_missing_from_the_search_is_listed_when_its_probe_answers() {
        let known = vec![tv("u1", "http://10.0.0.9:1819/")];
        let (devices, list) = merge_found(
            Vec::new(),
            vec![found("u1", "LG", "http://10.0.0.9:1819/")],
            &known,
        );
        assert_eq!(devices.len(), 1);
        assert_eq!(
            list,
            vec![KnownTv {
                location: "http://10.0.0.9:1819/".into(),
                udn: "u1".into(),
                name: "LG".into()
            }]
        );
        let (devices, list) = merge_found(Vec::new(), Vec::new(), &known);
        assert!(
            devices.is_empty(),
            "a TV that does not answer is not listed"
        );
        assert_eq!(list, known, "but it stays remembered");
    }

    #[test]
    fn the_search_wins_updates_location_and_moves_to_the_front() {
        let known = vec![tv("u2", "http://10.0.0.2/"), tv("u1", "http://10.0.0.9/")];
        let (devices, list) = merge_found(
            vec![found("u1", "New", "http://10.0.0.10/")],
            vec![found("u1", "Old", "http://10.0.0.9/")],
            &known,
        );
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].name, "New");
        assert_eq!(
            list.iter()
                .map(|t| (t.udn.as_str(), t.location.as_str()))
                .collect::<Vec<_>>(),
            vec![("u1", "http://10.0.0.10/"), ("u2", "http://10.0.0.2/")]
        );
    }

    #[test]
    fn the_remembered_list_is_capped() {
        let known: Vec<_> = (0..MAX_KNOWN_TVS)
            .map(|i| tv(&format!("k{i}"), "http://x/"))
            .collect();
        let (_, list) = merge_found(vec![found("new", "N", "http://n/")], Vec::new(), &known);
        assert_eq!(list.len(), MAX_KNOWN_TVS);
        assert_eq!(list[0].udn, "new");
        assert_eq!(
            list[MAX_KNOWN_TVS - 1].udn,
            format!("k{}", MAX_KNOWN_TVS - 2)
        );
    }

    #[test]
    fn host_of_a_location() {
        assert_eq!(
            host_ip("http://192.168.50.9:1819/"),
            Some(ip("192.168.50.9"))
        );
        assert_eq!(host_ip("http://tv.local/x"), None);
        assert_eq!(host_ip("http://[fe80::1]:80/x"), None);
    }

    // ---- the cast mode

    fn playing_machine(t: Instant) -> Machine {
        let mut m = Machine::new(0.0, 100.0);
        m.started(t);
        m.on_tv(Tv::State(TransportState::Transitioning), t);
        m.on_tv(Tv::State(TransportState::Playing), t);
        m
    }

    #[test]
    fn a_new_session_connects_then_waits_then_plays() {
        let t = Instant::now();
        let mut m = Machine::new(12.0, 100.0);
        assert_eq!(
            (m.phase(), m.position(), m.duration()),
            (Phase::Connecting, 12.0, Some(100.0))
        );
        m.started(t);
        assert_eq!(m.phase(), Phase::Waiting);
        assert!(
            m.on_tv(Tv::State(TransportState::Transitioning), t)
                .is_empty()
        );
        assert_eq!(m.phase(), Phase::Waiting);
        m.on_tv(Tv::State(TransportState::Playing), t);
        assert_eq!(m.phase(), Phase::Playing);
        m.on_tv(Tv::State(TransportState::Paused), t);
        assert_eq!(m.phase(), Phase::Paused);
        m.on_tv(Tv::Position(Some(30.5), Some(120.0)), t);
        assert_eq!((m.position(), m.duration()), (30.5, Some(120.0)));
        assert_eq!(Phase::Playing.key(), Key::CastStatePlaying);
    }

    #[test]
    fn four_seconds_of_transitioning_after_the_load_ask_to_accept_once() {
        let t = Instant::now();
        let mut m = Machine::new(0.0, 100.0);
        m.started(t);
        m.on_tv(
            Tv::State(TransportState::Transitioning),
            t + Duration::from_millis(500),
        );
        assert!(m.tick(t + Duration::from_secs(3)).is_empty());
        assert_eq!(
            m.tick(t + Duration::from_secs(4)),
            vec![Effect::Hint(Key::CastHintAccept)]
        );
        assert!(m.tick(t + Duration::from_secs(5)).is_empty(), "only once");
        // Once playing, a later transition (a seek) does not bring the hint back.
        m.on_tv(
            Tv::State(TransportState::Playing),
            t + Duration::from_secs(6),
        );
        m.on_tv(
            Tv::State(TransportState::Transitioning),
            t + Duration::from_secs(10),
        );
        assert!(m.tick(t + Duration::from_secs(20)).is_empty());
    }

    #[test]
    fn no_hint_when_the_tv_starts_in_time() {
        let t = Instant::now();
        let mut m = Machine::new(0.0, 100.0);
        m.started(t);
        m.on_tv(
            Tv::State(TransportState::Playing),
            t + Duration::from_secs(2),
        );
        assert!(m.tick(t + Duration::from_secs(10)).is_empty());
    }

    #[test]
    fn stopped_near_the_end_after_playing_leaves_as_ended() {
        let t = Instant::now();
        let mut m = playing_machine(t);
        m.on_tv(Tv::Position(Some(98.0), Some(100.0)), t);
        assert_eq!(
            m.on_tv(Tv::State(TransportState::Stopped), t),
            vec![Effect::Leave(Leave::Ended)]
        );
        assert!(
            m.on_tv(Tv::State(TransportState::NoMedia), t).is_empty(),
            "leaves once"
        );
        assert!(m.tick(t + Duration::from_secs(10)).is_empty());
    }

    #[test]
    fn stopped_in_the_middle_leaves_only_if_it_lasts() {
        let t = Instant::now();
        let mut m = playing_machine(t);
        m.on_tv(Tv::Position(Some(40.0), Some(100.0)), t);
        assert!(m.on_tv(Tv::State(TransportState::Stopped), t).is_empty());
        assert!(m.tick(t + Duration::from_secs(1)).is_empty());
        // A seek went through the stopped state and the TV plays again.
        m.on_tv(
            Tv::State(TransportState::Playing),
            t + Duration::from_millis(1500),
        );
        assert!(m.tick(t + Duration::from_secs(5)).is_empty());
        // This time it stays stopped.
        m.on_tv(
            Tv::State(TransportState::Stopped),
            t + Duration::from_secs(6),
        );
        assert_eq!(
            m.tick(t + Duration::from_secs(8)),
            vec![Effect::Leave(Leave::StoppedOnTv)]
        );
    }

    #[test]
    fn the_stop_of_a_reload_is_not_the_end() {
        let t = Instant::now();
        let mut m = playing_machine(t);
        m.on_tv(Tv::Position(Some(99.0), Some(100.0)), t);
        m.reload(t + Duration::from_secs(1)); // another audio track: the TV stops and loads again
        assert!(
            m.on_tv(
                Tv::State(TransportState::Stopped),
                t + Duration::from_secs(1)
            )
            .is_empty()
        );
        assert!(
            m.tick(t + Duration::from_secs(9))
                .iter()
                .all(|e| !matches!(e, Effect::Leave(_)))
        );
    }

    #[test]
    fn a_late_started_does_not_undo_what_the_tv_already_reported() {
        let t = Instant::now();
        let mut m = Machine::new(0.0, 100.0);
        // The TV plays before the "started" report reaches the machine.
        m.on_tv(Tv::Loaded, t);
        m.on_tv(Tv::State(TransportState::Playing), t);
        m.started(t + Duration::from_secs(1));
        assert_eq!(m.phase(), Phase::Playing);
        assert!(
            m.tick(t + Duration::from_secs(30)).is_empty(),
            "no accept hint for a TV that plays"
        );
        // A stop on the TV remote is still noticed.
        m.on_tv(
            Tv::State(TransportState::Stopped),
            t + Duration::from_secs(31),
        );
        assert_eq!(
            m.tick(t + Duration::from_secs(34)),
            vec![Effect::Leave(Leave::StoppedOnTv)]
        );
    }

    #[test]
    fn a_reload_waits_again_even_after_playing() {
        let t = Instant::now();
        let mut m = playing_machine(t);
        m.reload(t);
        assert_eq!(m.phase(), Phase::Waiting);
        assert_eq!(
            m.tick(t + ACCEPT_HINT_AFTER),
            vec![Effect::Hint(Key::CastHintAccept)]
        );
        m.on_tv(Tv::Loaded, t);
        m.started(t + Duration::from_secs(5));
        assert_eq!(m.phase(), Phase::Playing);
    }

    #[test]
    fn a_stop_before_anything_played_is_ignored() {
        let t = Instant::now();
        let mut m = Machine::new(0.0, 100.0);
        m.started(t);
        assert!(m.on_tv(Tv::State(TransportState::Stopped), t).is_empty());
        assert!(m.on_tv(Tv::State(TransportState::NoMedia), t).is_empty());
    }

    #[test]
    fn repeated_poll_errors_mean_the_network_is_lost() {
        let t = Instant::now();
        let mut m = playing_machine(t);
        assert!(m.on_tv(Tv::Error(CommandKind::Poll), t).is_empty());
        // The TV answered in between: the count starts again.
        m.on_tv(Tv::Position(Some(10.0), None), t);
        assert!(m.on_tv(Tv::Error(CommandKind::Poll), t).is_empty());
        assert_eq!(
            m.on_tv(Tv::Error(CommandKind::Poll), t),
            vec![Effect::Leave(Leave::Lost)]
        );
    }

    #[test]
    fn command_errors() {
        let t = Instant::now();
        let mut m = playing_machine(t);
        assert_eq!(
            m.on_tv(Tv::Error(CommandKind::Seek), t),
            vec![Effect::CommandFailed]
        );
        assert!(m.on_tv(Tv::Error(CommandKind::SetVolume), t).is_empty());
        assert_eq!(
            m.on_tv(Tv::Error(CommandKind::Load), t),
            vec![Effect::Leave(Leave::LoadFailed)]
        );
    }

    #[test]
    fn warnings_from_the_controller() {
        let t = Instant::now();
        let mut m = Machine::new(0.0, 100.0);
        m.started(t);
        assert_eq!(
            m.on_tv(Tv::NoConnection, t),
            vec![Effect::Hint(Key::CastHintNoConnection)]
        );
        assert_eq!(m.phase(), Phase::Error);
        m.on_tv(Tv::State(TransportState::Playing), t);
        assert_eq!(m.phase(), Phase::Playing, "it recovers when the TV plays");
        assert_eq!(
            m.on_tv(Tv::SubtitleUnavailable, t),
            vec![Effect::Hint(Key::CastSubtitleUnavailable)]
        );
    }

    #[test]
    fn lossy_hdr_conversions_warn_about_colors() {
        use lanterna_core::cast::Hdr;
        assert_eq!(
            plan_notice(&[
                Reason::AudioTrackNotDefault,
                Reason::HdrToneMapClipped(Hdr::Hdr10)
            ]),
            Some(Key::CastColorsDiffer)
        );
        assert_eq!(
            plan_notice(&[Reason::HdrToneMapFlat(Hdr::Hlg)]),
            Some(Key::CastColorsDiffer)
        );
        assert_eq!(
            plan_notice(&[Reason::HdrToneMapped(Hdr::Hdr10), Reason::ImageSubtitles]),
            None
        );
        assert_eq!(plan_notice(&[]), None);
    }
}
