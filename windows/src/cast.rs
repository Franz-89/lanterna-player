//! TV casting on the Windows side: which network adapters to search from, the list of TVs found, the
//! start-up flow (firewall, encoders, controller) that runs on a worker thread, and the pure
//! decision logic of the cast mode (what a stream of TV events means for the window).
//!
//! Nothing here touches the UI: results travel to the UI thread as [`CastEvent`]s through the
//! application's event queue, and `app/cast_ui.rs` applies them.

use std::marker::PhantomData;
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use lanterna_core::Player;
use lanterna_core::settings::{KnownTv, MAX_KNOWN_TVS};
use lanterna_core::cast::dlna::{CommandKind, DlnaError, description, ssdp};
use lanterna_core::cast::{
    CastController, CastError, CastListener, CastPrefs, CastSource, ControllerConfig, EncoderCaps, FfmpegObserver, Reason,
    Renderer, RendererInfo, TransportState, local_ip_towards,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::NetworkManagement::IpHelper::{
    GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH,
};
use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
use windows::Win32::System::Power::{ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{PCWSTR, w};

use crate::dialogs::{self, Buttons};
use crate::engine::{CoreEvent, Events};
use crate::firewall::{self, FirewallStatus};
use crate::strings::{self, Key};
use crate::util::wide;

// ---------------------------------------------------------------------------------------------
// Local network adapters
// ---------------------------------------------------------------------------------------------

/// `IF_TYPE_ETHERNET_CSMACD`.
const IF_ETHERNET: u32 = 6;
/// `IF_TYPE_IEEE80211`.
const IF_WIFI: u32 = 71;

/// Words in an adapter's name or description that mark a virtual adapter (the TV is never behind one).
const VIRTUAL_MARKERS: [&str; 6] = ["vethernet", "hyper-v", "virtualbox", "vmware", "wsl", "virtual"];

/// What matters of a network adapter for the search.
#[derive(Debug, Clone, PartialEq)]
pub struct AdapterInfo {
    pub name: String,
    pub description: String,
    pub if_type: u32,
    pub up: bool,
    pub addresses: Vec<Ipv4Addr>,
}

fn is_virtual(adapter: &AdapterInfo) -> bool {
    let text = format!("{} {}", adapter.name, adapter.description).to_lowercase();
    VIRTUAL_MARKERS.iter().any(|m| text.contains(m))
}

/// IPv4 addresses to search from: adapters that are up, Ethernet or Wi-Fi, not virtual, with an
/// address in a private range (10/8, 172.16/12, 192.168/16). VPNs are other interface types.
pub fn usable_addresses(adapters: &[AdapterInfo]) -> Vec<Ipv4Addr> {
    let mut out = Vec::new();
    for a in adapters.iter().filter(|a| a.up && matches!(a.if_type, IF_ETHERNET | IF_WIFI) && !is_virtual(a)) {
        for ip in a.addresses.iter().filter(|ip| ip.is_private()) {
            if !out.contains(ip) {
                out.push(*ip);
            }
        }
    }
    out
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
        let rc = unsafe { GetAdaptersAddresses(u32::from(AF_INET.0), flags, None, Some(head), &mut size) };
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
                    addresses.push(Ipv4Addr::from((*sock.cast::<SOCKADDR_IN>()).sin_addr.S_un.S_addr.to_ne_bytes()));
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

/// Searches from `adapters` and probes the remembered TVs at the same time (some TVs stop
/// answering the search while their renderer keeps working). Returns the TVs found and the updated
/// list of remembered ones.
pub fn discover(adapters: &[Ipv4Addr], known: &[KnownTv]) -> (Vec<CastDevice>, Vec<KnownTv>) {
    if adapters.is_empty() {
        return (Vec::new(), known.to_vec());
    }
    let (searched, probed) = std::thread::scope(|scope| {
        let probes: Vec<_> = known.iter().map(|tv| scope.spawn(move || probe(tv))).collect();
        let found = ssdp::discover(adapters, Duration::from_secs(3));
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

/// Combines the search results, the probes of remembered TVs and the remembered list: the devices
/// to list (a probed TV counts only when the search did not find it) and the new remembered list
/// (every TV found first, most recent first, then the ones not found, capped).
pub fn merge_found(searched: Vec<CastDevice>, probed: Vec<CastDevice>, known: &[KnownTv]) -> (Vec<CastDevice>, Vec<KnownTv>) {
    let mut devices: Vec<CastDevice> = Vec::new();
    for d in searched.into_iter().chain(probed) {
        if !devices.iter().any(|o| o.key == d.key) {
            devices.push(d);
        }
    }
    let mut list: Vec<KnownTv> = devices
        .iter()
        .filter(|d| !d.info.udn.is_empty())
        .map(|d| KnownTv { location: d.info.location.clone(), udn: d.info.udn.clone(), name: d.name.clone() })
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

/// Starts a search on a worker thread unless one is running. Returns true when it started.
pub fn spawn_search(events: &Arc<Events>, searching: &Arc<AtomicBool>, known: Vec<KnownTv>) -> bool {
    if searching.swap(true, Ordering::SeqCst) {
        return false;
    }
    // The guard clears the flag on every path: a normal end, a panic, or a thread that never started
    // (the closure is dropped with it).
    let guard = SearchGuard(Arc::clone(searching));
    let events = Arc::clone(events);
    let spawned = std::thread::Builder::new().name("lanterna-cast-search".into()).spawn(move || {
        let _guard = guard;
        let adapters = usable_addresses(&local_adapters());
        log::info!("cast: searching for TVs from {adapters:?}");
        let (devices, known) = discover(&adapters, &known);
        log::info!("cast: found {} TV(s): {:?}", devices.len(), devices.iter().map(|d| d.name.as_str()).collect::<Vec<_>>());
        events.push(CoreEvent::Cast(CastEvent::Devices(devices, known)));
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
// Firewall flow
// ---------------------------------------------------------------------------------------------

/// What to do about the firewall before the TV can read from Lanterna.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FirewallStep {
    /// Go on (allowed, or the state is unknown: the connection watchdog catches a block).
    Proceed,
    /// Explain, then ask Windows to add the rule (one UAC prompt).
    AskThenAllow,
    /// The network is public: the rule does not apply. Warn and offer the network settings; do not start.
    WarnPublic,
}

pub fn firewall_step(status: &FirewallStatus) -> FirewallStep {
    match status {
        FirewallStatus::Allowed | FirewallStatus::Unknown(_) => FirewallStep::Proceed,
        FirewallStatus::NotAllowed => FirewallStep::AskThenAllow,
        FirewallStatus::PublicNetwork => FirewallStep::WarnPublic,
    }
}

/// What came out of asking Windows for the rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AllowOutcome {
    Proceed,
    /// The user declined the Windows prompt.
    Declined,
    /// The rule could not be added.
    Failed,
}

pub fn allow_outcome<E>(result: &Result<bool, E>) -> AllowOutcome {
    match result {
        Ok(true) => AllowOutcome::Proceed,
        Ok(false) => AllowOutcome::Declined,
        Err(_) => AllowOutcome::Failed,
    }
}

// ---------------------------------------------------------------------------------------------
// Events from the worker threads to the UI thread
// ---------------------------------------------------------------------------------------------

/// Why a start (or a re-cast) did not happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The user declined the Windows prompt for the firewall rule.
    FirewallDeclined,
    FirewallError,
    /// The network is public (the user was told); also the user closing the explanation dialog.
    NotStarted,
    NoEncoder,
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
    /// A search finished.
    /// The TVs found and the updated list of remembered ones, to store in the settings.
    Devices(Vec<CastDevice>, Vec<KnownTv>),
    /// The TV was told to load the file (also after a re-cast); `volume` is the TV's volume when it said.
    Started { id: u64, reasons: Vec<Reason> },
    /// The TV's volume, read after the load went out.
    Volume { id: u64, volume: u8 },
    Failed { id: u64, failure: Failure },
    Tv { id: u64, event: Tv },
    /// The stop requested by the user went out; `position` is where the TV was.
    Stopped { id: u64, position: Option<f64> },
}

/// True when `new` is a TV position that makes the queued position `last` of the same session out of date.
pub fn replaces_position(new: &CastEvent, last: &CastEvent) -> bool {
    matches!((new, last), (CastEvent::Tv { id: a, event: Tv::Position(..) }, CastEvent::Tv { id: b, event: Tv::Position(..) }) if a == b)
}

/// Controller of the running session, filled by the worker once connected.
pub type ControllerSlot = Arc<Mutex<Option<Arc<CastController>>>>;

fn take_controller(slot: &ControllerSlot) -> Option<Arc<CastController>> {
    slot.lock().unwrap_or_else(|e| e.into_inner()).take()
}

pub fn controller_of(slot: &ControllerSlot) -> Option<Arc<CastController>> {
    slot.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Forwards the controller's events to the UI queue.
struct Relay {
    id: u64,
    events: Arc<Events>,
}

impl Relay {
    fn send(&self, event: Tv) {
        self.events.push(CoreEvent::Cast(CastEvent::Tv { id: self.id, event }));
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

fn failure_of(error: &CastError) -> Failure {
    match error {
        CastError::NoEncoder => Failure::NoEncoder,
        _ => Failure::Other,
    }
}

/// Everything a worker needs to start (or restart) the cast of the current file.
pub struct CastJob {
    pub id: u64,
    pub device: CastDevice,
    /// Handle of the main window (a message box parent), as an integer so the job stays `Send`.
    pub owner: isize,
    pub exe: PathBuf,
    pub ffmpeg: PathBuf,
    pub encoders: Arc<OnceLock<EncoderCaps>>,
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
        self.events.push(CoreEvent::Cast(event));
    }

    fn fail(&self, failure: Failure) {
        self.push(CastEvent::Failed { id: self.id, failure });
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }
}

/// Opens the network settings page of Windows.
fn open_network_settings() {
    let uri = wide("ms-settings:network-status");
    // SAFETY: NUL-terminated string outliving the call.
    unsafe {
        ShellExecuteW(None, w!("open"), PCWSTR(uri.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

/// Runs a start on a worker thread: firewall, encoders, controller, then the cast of the file.
pub fn spawn_start(job: CastJob, recasts: Arc<Recasts>) {
    let events = Arc::clone(&job.events);
    let id = job.id;
    let spawned = std::thread::Builder::new().name("lanterna-cast".into()).spawn(move || run_start(&job, &recasts));
    if let Err(e) = spawned {
        log::warn!("cast: cannot start the worker: {e}");
        events.push(CoreEvent::Cast(CastEvent::Failed { id, failure: Failure::Other }));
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

    fn lock(&self) -> std::sync::MutexGuard<'_, RecastsInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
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
        if let Err(e) = std::thread::Builder::new().name("lanterna-cast".into()).spawn(move || me.drain()) {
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

fn run_start(job: &CastJob, recasts: &Recasts) {
    let local_ip = local_ip_towards(job.device.ip).ok();
    let status = firewall::status(&job.exe, local_ip);
    log::info!("cast: firewall towards {} (from {local_ip:?}): {status:?}", job.device.name);
    match firewall_step(&status) {
        FirewallStep::Proceed => {}
        FirewallStep::AskThenAllow => {
            let owner = HWND(job.owner as *mut _);
            let agreed = dialogs::ask(owner, strings::text(Key::CastFirewallExplain), Buttons::OkCancel);
            // The cast may have been stopped while the dialog was open: no UAC prompt for it then.
            if job.cancelled() {
                return;
            }
            if !agreed {
                return job.fail(Failure::NotStarted);
            }
            let result = firewall::request_allow(&job.exe);
            if let Err(e) = &result {
                log::warn!("cast: cannot add the firewall rule: {e}");
            }
            if job.cancelled() {
                return;
            }
            match allow_outcome(&result) {
                AllowOutcome::Proceed => log::info!("cast: firewall rule added"),
                AllowOutcome::Declined => return job.fail(Failure::FirewallDeclined),
                AllowOutcome::Failed => return job.fail(Failure::FirewallError),
            }
        }
        FirewallStep::WarnPublic => {
            let open = dialogs::ask(HWND(job.owner as *mut _), strings::text(Key::CastPublicNetwork), Buttons::YesNo);
            if job.cancelled() {
                return;
            }
            if open {
                open_network_settings();
            }
            return job.fail(Failure::NotStarted);
        }
    }
    if job.cancelled() {
        return;
    }
    let encoders = *job.encoders.get_or_init(|| EncoderCaps::probe(&job.ffmpeg));
    let mut config = ControllerConfig::new(job.ffmpeg.clone());
    config.encoders = encoders;
    config.on_ffmpeg = Some(FfmpegObserver(Arc::new(|info| {
        // The transcoder logs the command line itself at INFO.
        log::debug!("cast: ffmpeg ({:?}) from {:.2} s: {}", info.pipeline, info.start, info.command_line);
    })));
    let listener = Arc::new(Relay { id: job.id, events: Arc::clone(&job.events) });
    let controller = match CastController::connect(Renderer::new(job.device.info.clone()), config, listener) {
        Ok(c) => Arc::new(c),
        Err(e) => {
            log::warn!("cast: cannot connect to {}: {e}", job.device.name);
            if job.cancelled() {
                return;
            }
            return job.fail(failure_of(&e));
        }
    };
    *job.slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(&controller));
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
    let Some(player) = &job.player else { return job.fail(Failure::Other) };
    let media = match player.cast_media() {
        Ok(m) => m,
        Err(e) => {
            log::warn!("cast: cannot describe the file: {e}");
            return job.fail(Failure::Other);
        }
    };
    let source = CastSource { path: job.path.clone(), title: job.title.clone(), cover: None, start_at: job.start_at };
    match controller.cast(&media, source, &job.prefs) {
        Ok(plan) => {
            log::info!("cast: plan {:?}, video {:?}, audio {:?}, subtitles {:?}, reasons {:?}", plan.mode, plan.video, plan.audio, plan.subtitles, plan.reasons);
            if job.cancelled() {
                // Stopped while the TV was loading: do not leave it playing.
                let _ = controller.stop();
                return;
            }
            // Before anything slow: the TV may already be reporting that it plays.
            job.push(CastEvent::Started { id: job.id, reasons: plan.reasons });
            if let Ok(volume) = controller.session().renderer().volume() {
                job.push(CastEvent::Volume { id: job.id, volume });
            }
        }
        Err(e) => {
            log::warn!("cast: cannot cast the file: {e}");
            if !job.cancelled() {
                job.fail(failure_of(&e));
            }
        }
    }
}

/// Stops the TV and closes the controller on a worker thread. With `report`, tells the UI where
/// the TV was as soon as the stop went out.
pub fn stop_in_background(controller: Option<Arc<CastController>>, events: &Arc<Events>, id: u64, report: bool) {
    let events = Arc::clone(events);
    let ticket = StopTicket::new();
    // If the thread cannot start, the controller must not be dropped here (on the UI thread, where
    // closing it could block): this extra reference keeps it alive for good, a small leak in a case
    // that only happens when the process is out of threads.
    let keep = controller.clone();
    let spawned = std::thread::Builder::new().name("lanterna-cast-stop".into()).spawn(move || {
        let _ticket = ticket;
        let position = controller.as_ref().and_then(|c| c.stop());
        if report {
            events.push(CoreEvent::Cast(CastEvent::Stopped { id, position }));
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
    let spawned = std::thread::Builder::new().name("lanterna-cast-stop".into()).spawn(move || {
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

/// Keeps the PC awake (not the display) while it lives. The execution state belongs to the thread
/// that sets it, so create and drop it on the UI thread.
pub struct SleepGuard(PhantomData<*const ()>);

impl SleepGuard {
    pub fn new() -> SleepGuard {
        // SAFETY: plain call; the state is restored in `drop` on the same thread.
        unsafe {
            SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
        }
        SleepGuard(PhantomData)
    }
}

impl Drop for SleepGuard {
    fn drop(&mut self) {
        // SAFETY: plain call.
        unsafe {
            SetThreadExecutionState(ES_CONTINUOUS);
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
        self.duration.is_some_and(|d| d > 0.0 && self.position >= d - END_MARGIN_SECS)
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
                        self.phase = if state == TransportState::Playing { Phase::Playing } else { Phase::Paused };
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
                if self.poll_errors >= POLL_ERRORS_TO_LOSE { self.leave(Leave::Lost) } else { Vec::new() }
            }
            Tv::Error(CommandKind::Load) => self.leave(Leave::LoadFailed),
            Tv::Error(CommandKind::Play | CommandKind::Pause | CommandKind::Seek) => vec![Effect::CommandFailed],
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
            && self.waiting_since.is_some_and(|t| now.saturating_duration_since(t) >= ACCEPT_HINT_AFTER)
        {
            self.accept_hint_shown = true;
            return vec![Effect::Hint(Key::CastHintAccept)];
        }
        if self.stopped_since.is_some_and(|t| now.saturating_duration_since(t) >= STOP_DEBOUNCE) {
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
    pub fn new(id: u64, device: CastDevice, path: PathBuf, machine: Machine, volume: f64, was_paused: bool) -> Active {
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
            _sleep: SleepGuard::new(),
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
    /// Keep the look of ASS subtitles by burning them in (a menu choice, kept for the session).
    pub keep_sub_style: bool,
    pub active: Option<Active>,
    /// When the last search started.
    pub last_search: Option<Instant>,
}

impl CastState {
    pub fn new() -> CastState {
        CastState {
            devices: Vec::new(),
            next_device_id: 1,
            next_session: 1,
            searching: Arc::new(AtomicBool::new(false)),
            encoders: Arc::new(OnceLock::new()),
            keep_sub_style: false,
            active: None,
            last_search: None,
        }
    }

    pub fn is_searching(&self) -> bool {
        self.searching.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adapter(name: &str, description: &str, if_type: u32, up: bool, addresses: &[&str]) -> AdapterInfo {
        AdapterInfo {
            name: name.into(),
            description: description.into(),
            if_type,
            up,
            addresses: addresses.iter().map(|a| a.parse().unwrap()).collect(),
        }
    }

    fn ip(s: &str) -> Ipv4Addr {
        s.parse().unwrap()
    }

    #[test]
    fn adapters_keep_real_lan_interfaces_only() {
        let adapters = vec![
            adapter("Ethernet", "Realtek PCIe GbE Family Controller", 6, true, &["192.168.50.218"]),
            adapter("Wi-Fi", "Intel(R) Wi-Fi 6 AX200 160MHz", 71, true, &["10.0.0.7", "169.254.3.4"]),
            adapter("vEthernet (WSL)", "Hyper-V Virtual Ethernet Adapter", 6, true, &["172.24.80.1"]),
            adapter("Ethernet 3", "VirtualBox Host-Only Ethernet Adapter", 6, true, &["192.168.56.1"]),
            adapter("VMware Network Adapter VMnet1", "VMware Virtual Ethernet Adapter for VMnet1", 6, true, &["192.168.80.1"]),
            adapter("NordLynx", "NordLynx Tunnel", 131, true, &["10.5.0.2"]),
            adapter("Tailscale", "Tailscale Tunnel", 53, true, &["100.101.102.103"]),
            adapter("Ethernet 2", "Disconnected NIC", 6, false, &["192.168.1.5"]),
            adapter("Loopback", "Software Loopback Interface 1", 24, true, &["127.0.0.1"]),
        ];
        assert_eq!(usable_addresses(&adapters), vec![ip("192.168.50.218"), ip("10.0.0.7")]);
    }

    #[test]
    fn only_private_ranges_are_searched() {
        let adapters = vec![adapter(
            "Ethernet",
            "NIC",
            6,
            true,
            &["8.8.8.8", "172.16.0.9", "172.31.255.1", "172.32.0.1", "100.64.0.1", "10.1.1.1", "192.168.0.2", "10.1.1.1"],
        )];
        assert_eq!(usable_addresses(&adapters), vec![ip("172.16.0.9"), ip("172.31.255.1"), ip("10.1.1.1"), ip("192.168.0.2")]);
        assert!(usable_addresses(&[]).is_empty());
    }

    #[test]
    fn wsl_and_virtual_names_are_recognised_in_either_field() {
        assert!(is_virtual(&adapter("vEthernet (Default Switch)", "x", 6, true, &[])));
        assert!(is_virtual(&adapter("Ethernet 5", "Microsoft Wi-Fi Direct Virtual Adapter", 71, true, &[])));
        assert!(is_virtual(&adapter("WSL", "x", 6, true, &[])));
        assert!(!is_virtual(&adapter("Ethernet", "Intel(R) Ethernet Connection (7) I219-V", 6, true, &[])));
    }

    #[test]
    fn this_pc_lists_its_adapters_without_failing() {
        let adapters = local_adapters();
        println!("{adapters:#?}");
        println!("usable: {:?}", usable_addresses(&adapters));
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
            av_transport: lanterna_core::cast::dlna::ServiceInfo { service_type: String::new(), control_url: String::new() },
            rendering_control: None,
            connection_manager: None,
        };
        describe_device(info, "192.168.1.9".parse().unwrap())
    }

    #[test]
    fn device_names_and_models() {
        let d = device("uuid:1", "[LG] webOS TV");
        assert_eq!((d.name.as_str(), d.model.as_str(), d.key.as_str()), ("[LG] webOS TV", "OLED55C31LA", "uuid:1"));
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
        merge_devices(&mut known, vec![device("a", "TV A"), device("b", "TV B")], t0, &mut next);
        assert_eq!(known.iter().map(|k| k.id).collect::<Vec<_>>(), vec![1, 2]);
        // A is seen again (renamed), B is missed once: both stay, ids are stable.
        merge_devices(&mut known, vec![device("a", "TV A2")], t0 + Duration::from_secs(300), &mut next);
        assert_eq!(known.len(), 2);
        assert_eq!((known[0].id, known[0].device.name.as_str()), (1, "TV A2"));
        // B is not seen for longer than the TTL: gone. A new TV gets a new id.
        merge_devices(&mut known, vec![device("c", "TV C"), device("a", "TV A2")], t0 + Duration::from_secs(800), &mut next);
        let ids: Vec<_> = known.iter().map(|k| (k.id, k.device.key.as_str())).collect();
        assert_eq!(ids, vec![(1, "a"), (3, "c")]);
        merge_devices(&mut known, Vec::new(), t0 + Duration::from_secs(800 + 700), &mut next);
        assert!(known.is_empty());
    }

    fn found(udn: &str, name: &str, location: &str) -> CastDevice {
        let mut d = device(udn, name);
        d.info.udn = udn.into();
        d.info.location = location.into();
        d
    }

    fn tv(udn: &str, location: &str) -> KnownTv {
        KnownTv { location: location.into(), udn: udn.into(), name: udn.into() }
    }

    #[test]
    fn a_tv_missing_from_the_search_is_listed_when_its_probe_answers() {
        let known = vec![tv("u1", "http://10.0.0.9:1819/")];
        let (devices, list) = merge_found(Vec::new(), vec![found("u1", "LG", "http://10.0.0.9:1819/")], &known);
        assert_eq!(devices.len(), 1);
        assert_eq!(list, vec![KnownTv { location: "http://10.0.0.9:1819/".into(), udn: "u1".into(), name: "LG".into() }]);
        let (devices, list) = merge_found(Vec::new(), Vec::new(), &known);
        assert!(devices.is_empty(), "a TV that does not answer is not listed");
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
        assert_eq!(list.iter().map(|t| (t.udn.as_str(), t.location.as_str())).collect::<Vec<_>>(), vec![("u1", "http://10.0.0.10/"), ("u2", "http://10.0.0.2/")]);
    }

    #[test]
    fn the_remembered_list_is_capped() {
        let known: Vec<_> = (0..MAX_KNOWN_TVS).map(|i| tv(&format!("k{i}"), "http://x/")).collect();
        let (_, list) = merge_found(vec![found("new", "N", "http://n/")], Vec::new(), &known);
        assert_eq!(list.len(), MAX_KNOWN_TVS);
        assert_eq!(list[0].udn, "new");
        assert_eq!(list[MAX_KNOWN_TVS - 1].udn, format!("k{}", MAX_KNOWN_TVS - 2));
    }

    #[test]
    fn host_of_a_location() {
        assert_eq!(host_ip("http://192.168.50.9:1819/"), Some(ip("192.168.50.9")));
        assert_eq!(host_ip("http://tv.local/x"), None);
        assert_eq!(host_ip("http://[fe80::1]:80/x"), None);
    }

    #[test]
    fn firewall_status_decides_the_step() {
        assert_eq!(firewall_step(&FirewallStatus::Allowed), FirewallStep::Proceed);
        assert_eq!(firewall_step(&FirewallStatus::Unknown("x".into())), FirewallStep::Proceed);
        assert_eq!(firewall_step(&FirewallStatus::NotAllowed), FirewallStep::AskThenAllow);
        assert_eq!(firewall_step(&FirewallStatus::PublicNetwork), FirewallStep::WarnPublic);
    }

    #[test]
    fn the_windows_prompt_outcome_decides_whether_to_go_on() {
        assert_eq!(allow_outcome::<()>(&Ok(true)), AllowOutcome::Proceed);
        assert_eq!(allow_outcome::<()>(&Ok(false)), AllowOutcome::Declined);
        assert_eq!(allow_outcome(&Err("netsh failed")), AllowOutcome::Failed);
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
        assert_eq!((m.phase(), m.position(), m.duration()), (Phase::Connecting, 12.0, Some(100.0)));
        m.started(t);
        assert_eq!(m.phase(), Phase::Waiting);
        assert!(m.on_tv(Tv::State(TransportState::Transitioning), t).is_empty());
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
        m.on_tv(Tv::State(TransportState::Transitioning), t + Duration::from_millis(500));
        assert!(m.tick(t + Duration::from_secs(3)).is_empty());
        assert_eq!(m.tick(t + Duration::from_secs(4)), vec![Effect::Hint(Key::CastHintAccept)]);
        assert!(m.tick(t + Duration::from_secs(5)).is_empty(), "only once");
        // Once playing, a later transition (a seek) does not bring the hint back.
        m.on_tv(Tv::State(TransportState::Playing), t + Duration::from_secs(6));
        m.on_tv(Tv::State(TransportState::Transitioning), t + Duration::from_secs(10));
        assert!(m.tick(t + Duration::from_secs(20)).is_empty());
    }

    #[test]
    fn no_hint_when_the_tv_starts_in_time() {
        let t = Instant::now();
        let mut m = Machine::new(0.0, 100.0);
        m.started(t);
        m.on_tv(Tv::State(TransportState::Playing), t + Duration::from_secs(2));
        assert!(m.tick(t + Duration::from_secs(10)).is_empty());
    }

    #[test]
    fn stopped_near_the_end_after_playing_leaves_as_ended() {
        let t = Instant::now();
        let mut m = playing_machine(t);
        m.on_tv(Tv::Position(Some(98.0), Some(100.0)), t);
        assert_eq!(m.on_tv(Tv::State(TransportState::Stopped), t), vec![Effect::Leave(Leave::Ended)]);
        assert!(m.on_tv(Tv::State(TransportState::NoMedia), t).is_empty(), "leaves once");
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
        m.on_tv(Tv::State(TransportState::Playing), t + Duration::from_millis(1500));
        assert!(m.tick(t + Duration::from_secs(5)).is_empty());
        // This time it stays stopped.
        m.on_tv(Tv::State(TransportState::Stopped), t + Duration::from_secs(6));
        assert_eq!(m.tick(t + Duration::from_secs(8)), vec![Effect::Leave(Leave::StoppedOnTv)]);
    }

    #[test]
    fn the_stop_of_a_reload_is_not_the_end() {
        let t = Instant::now();
        let mut m = playing_machine(t);
        m.on_tv(Tv::Position(Some(99.0), Some(100.0)), t);
        m.reload(t + Duration::from_secs(1)); // another audio track: the TV stops and loads again
        assert!(m.on_tv(Tv::State(TransportState::Stopped), t + Duration::from_secs(1)).is_empty());
        assert!(m.tick(t + Duration::from_secs(9)).iter().all(|e| !matches!(e, Effect::Leave(_))));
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
        assert!(m.tick(t + Duration::from_secs(30)).is_empty(), "no accept hint for a TV that plays");
        // A stop on the TV remote is still noticed.
        m.on_tv(Tv::State(TransportState::Stopped), t + Duration::from_secs(31));
        assert_eq!(m.tick(t + Duration::from_secs(34)), vec![Effect::Leave(Leave::StoppedOnTv)]);
    }

    #[test]
    fn a_reload_waits_again_even_after_playing() {
        let t = Instant::now();
        let mut m = playing_machine(t);
        m.reload(t);
        assert_eq!(m.phase(), Phase::Waiting);
        assert_eq!(m.tick(t + ACCEPT_HINT_AFTER), vec![Effect::Hint(Key::CastHintAccept)]);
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
        assert_eq!(m.on_tv(Tv::Error(CommandKind::Poll), t), vec![Effect::Leave(Leave::Lost)]);
    }

    #[test]
    fn command_errors() {
        let t = Instant::now();
        let mut m = playing_machine(t);
        assert_eq!(m.on_tv(Tv::Error(CommandKind::Seek), t), vec![Effect::CommandFailed]);
        assert!(m.on_tv(Tv::Error(CommandKind::SetVolume), t).is_empty());
        assert_eq!(m.on_tv(Tv::Error(CommandKind::Load), t), vec![Effect::Leave(Leave::LoadFailed)]);
    }

    #[test]
    fn warnings_from_the_controller() {
        let t = Instant::now();
        let mut m = Machine::new(0.0, 100.0);
        m.started(t);
        assert_eq!(m.on_tv(Tv::NoConnection, t), vec![Effect::Hint(Key::CastHintNoConnection)]);
        assert_eq!(m.phase(), Phase::Error);
        m.on_tv(Tv::State(TransportState::Playing), t);
        assert_eq!(m.phase(), Phase::Playing, "it recovers when the TV plays");
        assert_eq!(m.on_tv(Tv::SubtitleUnavailable, t), vec![Effect::Hint(Key::CastSubtitleUnavailable)]);
    }

    #[test]
    fn lossy_hdr_conversions_warn_about_colors() {
        use lanterna_core::cast::Hdr;
        assert_eq!(plan_notice(&[Reason::AudioTrackNotDefault, Reason::HdrToneMapClipped(Hdr::Hdr10)]), Some(Key::CastColorsDiffer));
        assert_eq!(plan_notice(&[Reason::HdrToneMapFlat(Hdr::Hlg)]), Some(Key::CastColorsDiffer));
        assert_eq!(plan_notice(&[Reason::HdrToneMapped(Hdr::Hdr10), Reason::ImageSubtitles]), None);
        assert_eq!(plan_notice(&[]), None);
    }
}
