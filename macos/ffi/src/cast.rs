//! TV casting for the Mac app: the list of TVs found on the network, the start-up flow (encoders,
//! controller) on worker threads, and the decisions about what a stream of TV reports means for the
//! window (the "cast mode" state machine).
//!
//! This is the Mac counterpart of `windows/src/cast.rs` and `windows/src/app/cast_ui.rs`, with the
//! Windows-only parts left out (the firewall flow, the adapter list from `GetAdaptersAddresses`) and
//! the Mac ones put in (`getifaddrs`). The Windows app keeps its state in the UI thread and gets
//! events through a queue; here every event is applied under one lock and the result is handed to the
//! Swift observer ([`CastObserver`]), which hops to the main thread. Swift never holds cast state of
//! its own beyond the last [`CastSnapshot`].

use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use lanterna_core as lc;
use lc::cast::dlna::{CommandKind, DlnaError, description, ssdp};
use lc::cast::{
    CastController, CastError, CastListener, CastPrefs, CastSource, ControllerConfig, EncoderCaps, FfmpegObserver, Quality, Reason,
    Renderer, RendererInfo, TransportState,
};
use lc::settings::{KnownTv as CoreKnownTv, MAX_KNOWN_TVS};

use crate::Player;

// ---------------------------------------------------------------------------------------------
// Types shared with Swift
// ---------------------------------------------------------------------------------------------

/// Quality of the video sent to a TV when it has to be converted (the setting).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, uniffi::Enum)]
pub enum CastQuality {
    #[default]
    Auto,
    P1080,
    P720,
    P2160,
}

impl From<Quality> for CastQuality {
    fn from(q: Quality) -> Self {
        match q {
            Quality::Auto => CastQuality::Auto,
            Quality::P1080 => CastQuality::P1080,
            Quality::P720 => CastQuality::P720,
            Quality::P2160 => CastQuality::P2160,
        }
    }
}

impl From<CastQuality> for Quality {
    fn from(q: CastQuality) -> Self {
        match q {
            CastQuality::Auto => Quality::Auto,
            CastQuality::P1080 => Quality::P1080,
            CastQuality::P720 => Quality::P720,
            CastQuality::P2160 => Quality::P2160,
        }
    }
}

/// A TV that was found once, kept in the settings so it can be probed directly next time.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct KnownTv {
    pub location: String,
    pub udn: String,
    pub name: String,
}

impl From<CoreKnownTv> for KnownTv {
    fn from(t: CoreKnownTv) -> Self {
        KnownTv { location: t.location, udn: t.udn, name: t.name }
    }
}

impl From<KnownTv> for CoreKnownTv {
    fn from(t: KnownTv) -> Self {
        CoreKnownTv { location: t.location, udn: t.udn, name: t.name }
    }
}

/// A TV of the cast list.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CastDeviceItem {
    /// Stable for the run: what [`CastCoordinator::start`] takes.
    pub id: u64,
    pub name: String,
    /// Model, empty when it adds nothing to the name.
    pub model: String,
}

/// The word shown after "Casting to <TV>".
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CastPhase {
    Connecting,
    Waiting,
    Playing,
    Paused,
    Error,
}

/// The running cast, as the window shows it.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CastSessionInfo {
    pub device_name: String,
    pub phase: CastPhase,
    /// Seconds: the TV's, until it reports its own the local one.
    pub position: f64,
    /// The TV's duration, 0 when unknown.
    pub duration: f64,
    /// Volume of the TV, 0 to 100.
    pub volume: f64,
    pub muted: bool,
    /// A stop requested by the user is under way.
    pub leaving: bool,
}

/// Everything the window needs to draw the cast button, the list and the remote-control mode.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CastSnapshot {
    /// The TVs found, sorted by name.
    pub devices: Vec<CastDeviceItem>,
    pub searching: bool,
    pub session: Option<CastSessionInfo>,
    /// Taken under the lock: the observer is told from several threads, so a snapshot (or a leave) with a
    /// smaller number than one already seen is stale and must be dropped.
    pub seq: u64,
}

/// A message for the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CastNotice {
    /// The TV shows nothing yet: it may be asking to allow the connection.
    AcceptHint,
    /// The TV is not reading the video.
    NoConnection,
    SubtitleUnavailable,
    /// HDR was turned into SDR in a lossy way.
    ColorsDiffer,
    /// A command did not reach the TV.
    CommandFailed,
    Ended,
    StoppedOnTv,
    Lost,
    Failed,
    NoEncoder,
}

/// What happens to the local playback when the cast mode ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CastResume {
    /// Continue playing from `position` (the user stopped the cast).
    Play,
    /// Wait there, paused (the cast ended by itself).
    Pause,
    /// Back to the local state from before the cast: paused or playing as it was, where it is.
    Restore,
}

/// The cast mode ended.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CastLeft {
    pub resume: CastResume,
    pub position: f64,
    /// The local playback was paused when the cast began (for `Restore`).
    pub was_paused: bool,
    pub notice: Option<CastNotice>,
    /// Same counter as `CastSnapshot::seq`: snapshots numbered below it describe the cast that just ended.
    pub seq: u64,
}

/// What the player wants cast.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CastRequest {
    pub device_id: u64,
    pub path: String,
    pub title: String,
    /// Where the local playback is, seconds.
    pub position: f64,
    pub duration: f64,
    /// Local volume, 0 to 100 (shown until the TV reports its own).
    pub volume: f64,
    /// The local playback is paused.
    pub paused: bool,
    pub quality: CastQuality,
    pub audio_track: Option<i64>,
    pub sub_track: Option<i64>,
    pub keep_sub_style: bool,
}

/// Receives what the cast does. Implemented in Swift. Methods run on worker threads: hop to the
/// main thread.
#[uniffi::export(with_foreign)]
pub trait CastObserver: Send + Sync {
    /// Something shown changed: the list, the search, or the running cast.
    fn on_snapshot(&self, snapshot: CastSnapshot);
    fn on_notice(&self, notice: CastNotice);
    /// The cast mode ended; the window resumes the local playback as told.
    fn on_left(&self, left: CastLeft);
    /// The list of remembered TVs changed: store it in the settings.
    fn on_known_tvs(&self, tvs: Vec<KnownTv>);
}

// ---------------------------------------------------------------------------------------------
// Local network adapters
// ---------------------------------------------------------------------------------------------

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
fn is_ethernet_name(name: &str) -> bool {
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
fn probe(tv: &CoreKnownTv) -> Option<CastDevice> {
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
    Hint(CastNotice),
    /// A command of the user did not reach the TV.
    CommandFailed,
    Leave(Leave),
}

#[derive(Debug, Clone)]
pub struct Machine {
    phase: CastPhase,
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
            phase: CastPhase::Connecting,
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

    pub fn phase(&self) -> CastPhase {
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
        if self.phase == CastPhase::Connecting {
            self.phase = CastPhase::Waiting;
        }
        self.waiting_since = Some(now);
    }

    /// A new load is requested (another audio or subtitle track): the TV stops and loads again, and
    /// the machine waits for it to play.
    pub fn reload(&mut self, now: Instant) {
        self.phase = CastPhase::Waiting;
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
                        self.phase = if state == TransportState::Playing { CastPhase::Playing } else { CastPhase::Paused };
                        self.saw_playing = true;
                        self.reloading = false;
                        self.waiting_since = None;
                        self.stopped_since = None;
                    }
                    TransportState::Transitioning => {
                        self.stopped_since = None;
                        if self.phase != CastPhase::Error {
                            self.phase = CastPhase::Waiting;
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
                self.phase = CastPhase::Playing;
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
            Tv::SubtitleUnavailable => vec![Effect::Hint(CastNotice::SubtitleUnavailable)],
            Tv::NoConnection => {
                if !self.saw_playing {
                    self.phase = CastPhase::Error;
                }
                vec![Effect::Hint(CastNotice::NoConnection)]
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
            return vec![Effect::Hint(CastNotice::AcceptHint)];
        }
        if self.stopped_since.is_some_and(|t| now.saturating_duration_since(t) >= STOP_DEBOUNCE) {
            return self.leave(Leave::StoppedOnTv);
        }
        Vec::new()
    }
}

/// The notice about colors for a plan whose HDR is turned into SDR in a lossy way.
pub fn plan_notice(reasons: &[Reason]) -> Option<CastNotice> {
    reasons
        .iter()
        .any(|r| matches!(r, Reason::HdrToneMapClipped(_) | Reason::HdrToneMapFlat(_)))
        .then_some(CastNotice::ColorsDiffer)
}

// ---------------------------------------------------------------------------------------------
// Workers
// ---------------------------------------------------------------------------------------------

/// Why a start (or a re-cast) did not happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Failure {
    NoEncoder,
    Other,
}

/// Events from the worker threads.
#[derive(Debug, Clone)]
enum CastEvent {
    /// A search finished: the TVs found and the updated list of remembered ones.
    Devices(Vec<CastDevice>, Vec<CoreKnownTv>),
    /// The TV was told to load the file (also after a re-cast).
    Started { id: u64, reasons: Vec<Reason> },
    /// The TV's volume, read after the load went out.
    Volume { id: u64, volume: u8 },
    Failed { id: u64, failure: Failure },
    Tv { id: u64, event: Tv },
    /// The stop requested by the user went out; `position` is where the TV was.
    Stopped { id: u64, position: Option<f64> },
}

/// Controller of the running session, filled by the worker once connected.
type ControllerSlot = Arc<Mutex<Option<Arc<CastController>>>>;

fn take_controller(slot: &ControllerSlot) -> Option<Arc<CastController>> {
    slot.lock().unwrap_or_else(|e| e.into_inner()).take()
}

fn controller_of(slot: &ControllerSlot) -> Option<Arc<CastController>> {
    slot.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Forwards the controller's events to the coordinator.
struct Relay {
    id: u64,
    shared: Arc<Shared>,
}

impl Relay {
    fn send(&self, event: Tv) {
        self.shared.on_event(CastEvent::Tv { id: self.id, event });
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
struct CastJob {
    id: u64,
    device: CastDevice,
    ffmpeg: PathBuf,
    encoders: Arc<OnceLock<EncoderCaps>>,
    player: Arc<lc::Player>,
    path: PathBuf,
    title: String,
    start_at: f64,
    prefs: CastPrefs,
    shared: Arc<Shared>,
    slot: ControllerSlot,
    cancel: Arc<AtomicBool>,
}

impl CastJob {
    fn fail(&self, failure: Failure) {
        self.shared.on_event(CastEvent::Failed { id: self.id, failure });
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }
}

/// Serializes the casts of one session: one runs at a time, and a request that comes while another is
/// under way (or while the controller is still connecting) replaces the one waiting, so the latest
/// choice of tracks wins and the TV is never loaded out of order.
#[derive(Default)]
struct Recasts {
    inner: Mutex<RecastsInner>,
}

#[derive(Default)]
struct RecastsInner {
    pending: Option<CastJob>,
    running: bool,
}

impl Recasts {
    fn lock(&self) -> std::sync::MutexGuard<'_, RecastsInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Casts the file again with the choices of `job` (another audio or subtitle track).
    fn request(self: &Arc<Self>, job: CastJob) {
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

/// Runs a start on a worker thread: encoders, controller, then the cast of the file.
fn spawn_start(job: CastJob, recasts: Arc<Recasts>) {
    let shared = Arc::clone(&job.shared);
    let id = job.id;
    let spawned = std::thread::Builder::new().name("lanterna-cast".into()).spawn(move || run_start(&job, &recasts));
    if let Err(e) = spawned {
        log::warn!("cast: cannot start the worker: {e}");
        shared.on_event(CastEvent::Failed { id, failure: Failure::Other });
    }
}

fn run_start(job: &CastJob, recasts: &Recasts) {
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
    let listener = Arc::new(Relay { id: job.id, shared: Arc::clone(&job.shared) });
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
    let media = match job.player.cast_media() {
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
            job.shared.on_event(CastEvent::Started { id: job.id, reasons: plan.reasons });
            if let Ok(volume) = controller.session().renderer().volume() {
                job.shared.on_event(CastEvent::Volume { id: job.id, volume });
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

/// Stops being counted as a stop in flight when dropped.
struct StopTicket(Arc<std::sync::atomic::AtomicUsize>);

impl StopTicket {
    fn new(counter: &Arc<std::sync::atomic::AtomicUsize>) -> StopTicket {
        counter.fetch_add(1, Ordering::SeqCst);
        StopTicket(Arc::clone(counter))
    }
}

impl Drop for StopTicket {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Clears the "searching" flag when dropped.
struct SearchGuard(Arc<AtomicBool>);

impl Drop for SearchGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

// ---------------------------------------------------------------------------------------------
// State kept by the application
// ---------------------------------------------------------------------------------------------

/// The cast mode of the window: one TV, one file.
struct Active {
    id: u64,
    device: CastDevice,
    /// The file being cast.
    path: PathBuf,
    title: String,
    player: Arc<lc::Player>,
    slot: ControllerSlot,
    cancel: Arc<AtomicBool>,
    machine: Machine,
    /// Volume of the TV as shown on the bar, 0 to 100.
    volume: f64,
    /// The volume before muting, when muted from the window.
    muted_from: Option<f64>,
    /// A stop requested by the user is under way.
    leaving: bool,
    /// The TV was told to load the file at least once (a later failure is a re-cast failing).
    started_once: bool,
    /// The local playback was paused when the cast began (restored when it ends without the TV playing).
    was_paused: bool,
    /// The casts of this session, one at a time.
    recasts: Arc<Recasts>,
}

#[derive(Default)]
struct State {
    devices: Vec<KnownDevice>,
    next_device_id: u64,
    next_session: u64,
    active: Option<Active>,
    /// Quality, remembered from the last start for re-casts.
    quality: CastQuality,
}

/// What an event changed, to tell the observer once the lock is released.
#[derive(Default)]
struct Outcome {
    changed: bool,
    notices: Vec<CastNotice>,
    left: Option<CastLeft>,
    known: Option<Vec<KnownTv>>,
}

/// How long closing the application waits for the TV to be stopped.
const EXIT_WAIT: Duration = Duration::from_millis(3200);

pub(crate) struct Shared {
    state: Mutex<State>,
    observer: Arc<dyn CastObserver>,
    searching: Arc<AtomicBool>,
    /// The last number given to a snapshot or a leave (always taken with the state lock held).
    seq: std::sync::atomic::AtomicU64,
    encoders: Arc<OnceLock<EncoderCaps>>,
    ffmpeg: PathBuf,
    /// The addresses to search from (the interfaces of this Mac; replaced in tests).
    adapters: Box<dyn Fn() -> Vec<Ipv4Addr> + Send + Sync>,
    stops_in_flight: Arc<std::sync::atomic::AtomicUsize>,
}

impl Shared {
    fn new(observer: Arc<dyn CastObserver>, ffmpeg: PathBuf, adapters: Box<dyn Fn() -> Vec<Ipv4Addr> + Send + Sync>) -> Arc<Shared> {
        Arc::new(Shared {
            state: Mutex::new(State { next_device_id: 1, next_session: 1, ..State::default() }),
            observer,
            searching: Arc::new(AtomicBool::new(false)),
            seq: std::sync::atomic::AtomicU64::new(0),
            encoders: Arc::new(OnceLock::new()),
            ffmpeg,
            adapters,
            stops_in_flight: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn snapshot_of(&self, state: &State) -> CastSnapshot {
        let mut devices: Vec<CastDeviceItem> = state
            .devices
            .iter()
            .map(|k| CastDeviceItem { id: k.id, name: k.device.name.clone(), model: k.device.model.clone() })
            .collect();
        devices.sort_by_key(|d| d.name.to_lowercase());
        let session = state.active.as_ref().map(|a| CastSessionInfo {
            device_name: a.device.name.clone(),
            phase: if a.leaving { CastPhase::Waiting } else { a.machine.phase() },
            position: a.machine.position(),
            duration: a.machine.duration().unwrap_or(0.0),
            volume: a.volume,
            muted: a.muted_from.is_some(),
            leaving: a.leaving,
        });
        CastSnapshot { devices, searching: self.searching.load(Ordering::SeqCst), session, seq: self.seq.fetch_add(1, Ordering::SeqCst) + 1 }
    }

    pub(crate) fn snapshot(&self) -> CastSnapshot {
        self.snapshot_of(&self.lock())
    }

    /// Tells the observer what `outcome` says, after the lock is released.
    fn publish(&self, outcome: Outcome) {
        if let Some(known) = outcome.known {
            self.observer.on_known_tvs(known);
        }
        for notice in outcome.notices {
            self.observer.on_notice(notice);
        }
        if let Some(left) = outcome.left {
            self.observer.on_left(left);
        }
        if outcome.changed {
            self.observer.on_snapshot(self.snapshot());
        }
    }

    // ------------------------------------------------------------------ search

    /// Starts a search on a worker thread unless one is running. True when it started.
    pub(crate) fn spawn_search(self: &Arc<Self>, known: Vec<CoreKnownTv>) -> bool {
        if self.searching.swap(true, Ordering::SeqCst) {
            return false;
        }
        // The guard clears the flag on every path: a normal end, a panic, or a thread that never
        // started (the closure is dropped with it).
        let guard = SearchGuard(Arc::clone(&self.searching));
        let me = Arc::clone(self);
        let spawned = std::thread::Builder::new().name("lanterna-cast-search".into()).spawn(move || {
            let adapters = (me.adapters)();
            log::info!("cast: searching for TVs from {adapters:?}");
            let (devices, known) = discover(&adapters, &known);
            log::info!("cast: found {} TV(s): {:?}", devices.len(), devices.iter().map(|d| d.name.as_str()).collect::<Vec<_>>());
            // The flag goes before the result, so the snapshot of the result says "not searching".
            drop(guard);
            me.on_event(CastEvent::Devices(devices, known));
        });
        if let Err(e) = spawned {
            log::warn!("cast: cannot start the search thread: {e}");
            return false;
        }
        self.observer.on_snapshot(self.snapshot());
        true
    }

    // ------------------------------------------------------------------ events

    fn on_event(self: &Arc<Self>, event: CastEvent) {
        let outcome = {
            let mut state = self.lock();
            self.apply(&mut state, event)
        };
        self.publish(outcome);
    }

    fn apply(self: &Arc<Self>, state: &mut State, event: CastEvent) -> Outcome {
        let now = Instant::now();
        let mut out = Outcome::default();
        match event {
            CastEvent::Devices(found, known) => {
                let before = state.devices.len();
                let (mut next_id, mut devices) = (state.next_device_id, std::mem::take(&mut state.devices));
                merge_devices(&mut devices, found, now, &mut next_id);
                state.devices = devices;
                state.next_device_id = next_id;
                if state.devices.len() != before {
                    log::info!("cast: {} TV(s) known", state.devices.len());
                }
                out.known = Some(known.into_iter().map(KnownTv::from).collect());
                out.changed = true;
            }
            CastEvent::Volume { id, volume } => {
                if let Some(active) = current(state, id).filter(|a| !a.leaving) {
                    active.volume = f64::from(volume).min(100.0);
                    out.changed = true;
                }
            }
            CastEvent::Started { id, reasons } => {
                if let Some(active) = current(state, id) {
                    active.machine.started(now);
                    active.started_once = true;
                    out.notices.extend(plan_notice(&reasons));
                    out.changed = true;
                }
            }
            CastEvent::Failed { id, failure } => {
                let Some(active) = current(state, id) else { return out };
                if active.leaving {
                    // The user already stopped: the stop's own report ends the cast.
                    return out;
                }
                let (resume, position) =
                    if active.started_once { (CastResume::Pause, active.machine.position()) } else { (CastResume::Restore, 0.0) };
                let notice = match failure {
                    Failure::NoEncoder => CastNotice::NoEncoder,
                    Failure::Other => CastNotice::Failed,
                };
                out.left = self.end_cast(state, resume, position, Some(notice), true);
                out.changed = true;
            }
            CastEvent::Tv { id, event } => {
                let Some(active) = current(state, id) else { return out };
                if active.leaving {
                    return out;
                }
                let effects = active.machine.on_tv(event, now);
                self.apply_effects(state, effects, &mut out);
                out.changed = true;
            }
            CastEvent::Stopped { id, position } => {
                let Some(active) = current(state, id) else { return out };
                if active.leaving {
                    let pos = position.unwrap_or(active.machine.position());
                    // Playing again, unless it was paused here and the TV was not playing either.
                    let play = !active.was_paused || active.machine.phase() == CastPhase::Playing;
                    out.left = self.end_cast(state, if play { CastResume::Play } else { CastResume::Pause }, pos, None, false);
                    out.changed = true;
                }
            }
        }
        out
    }

    fn apply_effects(self: &Arc<Self>, state: &mut State, effects: Vec<Effect>, out: &mut Outcome) {
        for effect in effects {
            let Some(active) = state.active.as_ref() else { return };
            let position = active.machine.position();
            let duration = active.machine.duration().unwrap_or(0.0);
            let leave = |me: &Arc<Self>, state: &mut State, resume, pos, notice| me.end_cast(state, resume, pos, Some(notice), true);
            match effect {
                Effect::Hint(notice) => out.notices.push(notice),
                Effect::CommandFailed => out.notices.push(CastNotice::CommandFailed),
                Effect::Leave(Leave::Ended) => {
                    out.left = leave(self, state, CastResume::Pause, (duration - 1.0).max(0.0), CastNotice::Ended)
                }
                Effect::Leave(Leave::StoppedOnTv) => out.left = leave(self, state, CastResume::Pause, position, CastNotice::StoppedOnTv),
                Effect::Leave(Leave::Lost) => out.left = leave(self, state, CastResume::Pause, position, CastNotice::Lost),
                Effect::Leave(Leave::LoadFailed) => out.left = leave(self, state, CastResume::Pause, position, CastNotice::Failed),
            }
            out.changed = true;
        }
    }

    /// Leaves the cast mode. `stop_tv`: the TV still has to be stopped (on a worker).
    fn end_cast(
        self: &Arc<Self>,
        state: &mut State,
        resume: CastResume,
        position: f64,
        notice: Option<CastNotice>,
        stop_tv: bool,
    ) -> Option<CastLeft> {
        let active = state.active.take()?;
        active.cancel.store(true, Ordering::SeqCst);
        if stop_tv {
            self.stop_in_background(take_controller(&active.slot), active.id, false);
        }
        log::info!("cast: left the cast mode ({resume:?} at {position:.1} s)");
        Some(CastLeft { resume, position, was_paused: active.was_paused, notice, seq: self.seq.fetch_add(1, Ordering::SeqCst) + 1 })
    }

    /// Stops the TV and closes the controller on a worker thread. With `report`, tells the window
    /// where the TV was as soon as the stop went out.
    fn stop_in_background(self: &Arc<Self>, controller: Option<Arc<CastController>>, id: u64, report: bool) {
        let me = Arc::clone(self);
        let ticket = StopTicket::new(&self.stops_in_flight);
        // If the thread cannot start, the controller must not be dropped here (closing it could
        // block the caller): this extra reference keeps it alive for good, a small leak in a case
        // that only happens when the process is out of threads.
        let keep = controller.clone();
        let spawned = std::thread::Builder::new().name("lanterna-cast-stop".into()).spawn(move || {
            let _ticket = ticket;
            let position = controller.as_ref().and_then(|c| c.stop());
            if report {
                me.on_event(CastEvent::Stopped { id, position });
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

    // ------------------------------------------------------------------ ticker

    /// Once a second while casting: hints and stop detection. False when the session is over.
    fn tick(self: &Arc<Self>, id: u64) -> bool {
        let outcome = {
            let mut state = self.lock();
            let Some(active) = current(&mut state, id) else { return false };
            if active.leaving {
                return true;
            }
            let effects = active.machine.tick(Instant::now());
            let mut out = Outcome::default();
            self.apply_effects(&mut state, effects, &mut out);
            out
        };
        self.publish(outcome);
        true
    }
}

fn current(state: &mut State, id: u64) -> Option<&mut Active> {
    state.active.as_mut().filter(|a| a.id == id)
}

// ---------------------------------------------------------------------------------------------
// Commands (the transport of the window acts on the TV while casting)
// ---------------------------------------------------------------------------------------------

impl Shared {
    /// Starts casting `request.path` to the TV `request.device_id`. False when a cast is already
    /// running or the TV is not in the list.
    fn start(self: &Arc<Self>, player: Arc<lc::Player>, request: CastRequest) -> bool {
        let (job, recasts, id) = {
            let mut state = self.lock();
            if state.active.is_some() {
                return false;
            }
            let Some(device) = state.devices.iter().find(|k| k.id == request.device_id).map(|k| k.device.clone()) else {
                return false;
            };
            let id = state.next_session;
            state.next_session += 1;
            let path = PathBuf::from(&request.path);
            let slot: ControllerSlot = Arc::new(Mutex::new(None));
            let cancel = Arc::new(AtomicBool::new(false));
            let recasts = Arc::new(Recasts::default());
            let prefs = CastPrefs {
                quality: request.quality.into(),
                audio_track: request.audio_track,
                sub_track: request.sub_track,
                keep_sub_style: request.keep_sub_style,
            };
            log::info!("cast: starting on {} ({}) at {:.1} s", device.name, device.ip, request.position);
            let job = CastJob {
                id,
                device: device.clone(),
                ffmpeg: self.ffmpeg.clone(),
                encoders: Arc::clone(&self.encoders),
                player: Arc::clone(&player),
                path: path.clone(),
                title: request.title.clone(),
                start_at: request.position,
                prefs,
                shared: Arc::clone(self),
                slot: Arc::clone(&slot),
                cancel: Arc::clone(&cancel),
            };
            state.quality = request.quality;
            state.active = Some(Active {
                id,
                device,
                path,
                title: request.title,
                player,
                slot,
                cancel,
                machine: Machine::new(request.position, request.duration),
                volume: request.volume.clamp(0.0, 100.0),
                muted_from: None,
                leaving: false,
                started_once: false,
                was_paused: request.paused,
                recasts: Arc::clone(&recasts),
            });
            (job, recasts, id)
        };
        spawn_start(job, recasts);
        let me = Arc::clone(self);
        let _ = std::thread::Builder::new().name("lanterna-cast-tick".into()).spawn(move || {
            loop {
                std::thread::sleep(Duration::from_secs(1));
                if !me.tick(id) {
                    break;
                }
            }
        });
        self.observer.on_snapshot(self.snapshot());
        true
    }

    /// The audio or subtitle track changed: the TV plays the file again from where it is, with the
    /// new choice.
    fn recast(self: &Arc<Self>, audio_track: Option<i64>, sub_track: Option<i64>, keep_sub_style: bool) {
        let (job, recasts) = {
            let mut state = self.lock();
            let quality = state.quality;
            let Some(active) = state.active.as_mut().filter(|a| !a.leaving) else { return };
            let start_at = active.machine.position();
            // While the controller is still connecting nothing is loaded yet: the start uses these choices.
            if controller_of(&active.slot).is_some() {
                active.machine.reload(Instant::now());
            }
            log::info!("cast: tracks changed, casting again from {start_at:.1} s");
            let job = CastJob {
                id: active.id,
                device: active.device.clone(),
                ffmpeg: self.ffmpeg.clone(),
                encoders: Arc::clone(&self.encoders),
                player: Arc::clone(&active.player),
                path: active.path.clone(),
                title: active.title.clone(),
                start_at,
                prefs: CastPrefs { quality: quality.into(), audio_track, sub_track, keep_sub_style },
                shared: Arc::clone(self),
                slot: Arc::clone(&active.slot),
                cancel: Arc::clone(&active.cancel),
            };
            (job, Arc::clone(&active.recasts))
        };
        recasts.request(job);
        self.observer.on_snapshot(self.snapshot());
    }

    /// The user asks to stop: the TV is stopped on a worker and the window resumes from where the TV was.
    fn stop(self: &Arc<Self>) {
        let (id, controller) = {
            let mut state = self.lock();
            let Some(active) = state.active.as_mut() else { return };
            if active.leaving {
                return;
            }
            active.leaving = true;
            active.cancel.store(true, Ordering::SeqCst);
            (active.id, take_controller(&active.slot))
        };
        log::info!("cast: stopping on request");
        self.stop_in_background(controller, id, true);
        self.observer.on_snapshot(self.snapshot());
    }

    fn controller(&self) -> Option<Arc<CastController>> {
        self.lock().active.as_ref().and_then(|a| controller_of(&a.slot))
    }

    fn play(&self) {
        if let Some(c) = self.controller() {
            c.play();
        }
    }

    fn pause(&self) {
        if let Some(c) = self.controller() {
            c.pause();
        }
    }

    fn toggle_pause(&self) {
        let phase = self.lock().active.as_ref().map(|a| a.machine.phase());
        match phase {
            Some(CastPhase::Playing) => self.pause(),
            Some(CastPhase::Paused) => self.play(),
            _ => {}
        }
    }

    /// Asks the TV to jump to `secs` (kept inside the file) and shows it at once.
    fn seek(self: &Arc<Self>, secs: f64) {
        let target = {
            let mut state = self.lock();
            let Some(active) = state.active.as_mut().filter(|a| !a.leaving) else { return };
            let Some(controller) = controller_of(&active.slot) else { return };
            let end = active.machine.duration().map_or(f64::MAX, |d| (d - 1.0).max(0.0));
            let target = secs.clamp(0.0, end);
            controller.seek(target);
            active.machine.set_position(target);
            target
        };
        log::debug!("cast: seek to {target:.1} s");
        self.observer.on_snapshot(self.snapshot());
    }

    /// Volume of the TV, 0 to 100.
    fn set_volume(self: &Arc<Self>, volume: f64) {
        {
            let mut state = self.lock();
            let Some(active) = state.active.as_mut().filter(|a| !a.leaving) else { return };
            let v = volume.round().clamp(0.0, 100.0);
            active.volume = v;
            if v > 0.0 {
                active.muted_from = None;
            }
            if let Some(c) = controller_of(&active.slot) {
                c.set_volume(v as u8);
            }
        }
        self.observer.on_snapshot(self.snapshot());
    }

    fn toggle_mute(self: &Arc<Self>) {
        {
            let mut state = self.lock();
            let Some(active) = state.active.as_mut().filter(|a| !a.leaving) else { return };
            let target = if active.muted_from.is_none() {
                active.muted_from = Some(active.volume.max(10.0));
                0.0
            } else {
                active.muted_from.take().unwrap_or(20.0)
            };
            active.volume = target;
            if let Some(c) = controller_of(&active.slot) {
                c.set_volume(target as u8);
            }
        }
        self.observer.on_snapshot(self.snapshot());
    }

    /// Another file is being opened: the TV stops and the window goes back to its local state.
    fn leave(self: &Arc<Self>) {
        let left = {
            let mut state = self.lock();
            self.end_cast(&mut state, CastResume::Restore, 0.0, None, true)
        };
        if left.is_some() {
            self.publish(Outcome { changed: true, left, ..Outcome::default() });
        }
    }

    /// Closing the application: the TV is stopped before the process goes, within a few seconds.
    fn shutdown(self: &Arc<Self>) {
        let started = Instant::now();
        let active = self.lock().active.take();
        if let Some(active) = active {
            active.cancel.store(true, Ordering::SeqCst);
            if let Some(controller) = take_controller(&active.slot) {
                self.disconnect_within(controller, EXIT_WAIT);
            }
        }
        // A stop the user asked for earlier may still be on its way to the TV.
        let end = started + EXIT_WAIT;
        while self.stops_in_flight.load(Ordering::SeqCst) > 0 && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Closes the controller (which stops the TV, within 3 s) and waits at most `limit`.
    fn disconnect_within(&self, controller: Arc<CastController>, limit: Duration) {
        let (tx, rx) = channel();
        let ticket = StopTicket::new(&self.stops_in_flight);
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
}

// ---------------------------------------------------------------------------------------------
// The object Swift holds
// ---------------------------------------------------------------------------------------------

/// Finds the TVs on the network and casts the open file to one of them. One per window.
#[derive(uniffi::Object)]
pub struct CastCoordinator {
    shared: Arc<Shared>,
}

impl CastCoordinator {
    /// Like [`CastCoordinator::new`] but searching from `adapters` instead of this Mac's interfaces
    /// (tests search from none: only the remembered TVs are probed).
    pub fn with_adapters(observer: Arc<dyn CastObserver>, ffmpeg_path: Option<String>, adapters: Vec<Ipv4Addr>) -> Arc<CastCoordinator> {
        let ffmpeg = ffmpeg_path.map_or_else(|| PathBuf::from("/nonexistent/lanterna-ffmpeg"), PathBuf::from);
        Arc::new(CastCoordinator { shared: Shared::new(observer, ffmpeg, Box::new(move || adapters.clone())) })
    }
}

#[uniffi::export]
impl CastCoordinator {
    /// `ffmpeg_path` is the `ffmpeg` to convert files with (`None` when there is none: files the TV
    /// plays as they are still work).
    #[uniffi::constructor]
    pub fn new(observer: Arc<dyn CastObserver>, ffmpeg_path: Option<String>) -> Arc<CastCoordinator> {
        let ffmpeg = ffmpeg_path.map_or_else(|| PathBuf::from("/nonexistent/lanterna-ffmpeg"), PathBuf::from);
        let adapters: Box<dyn Fn() -> Vec<Ipv4Addr> + Send + Sync> = Box::new(|| usable_addresses(&local_adapters()));
        Arc::new(CastCoordinator { shared: Shared::new(observer, ffmpeg, adapters) })
    }

    /// Searches for TVs (and probes the remembered ones) unless a search is running. The result comes
    /// through the observer. True when a search started.
    pub fn search(&self, known: Vec<KnownTv>) -> bool {
        self.shared.spawn_search(known.into_iter().map(Into::into).collect())
    }

    pub fn snapshot(&self) -> CastSnapshot {
        self.shared.snapshot()
    }

    /// Whether the conversion of files is possible: an `ffmpeg` that runs and has a video encoder.
    /// Known once the first cast has probed the encoders.
    pub fn encoders_known_missing(&self) -> bool {
        self.shared.encoders.get().is_some_and(|caps| !caps.h264)
    }

    /// Casts the open file. False when a cast is running or the TV is gone from the list.
    pub fn start(&self, player: Arc<Player>, request: CastRequest) -> bool {
        self.shared.start(Arc::clone(&player.inner), request)
    }

    /// Another audio or subtitle track was chosen: plays again from where the TV is.
    pub fn recast(&self, audio_track: Option<i64>, sub_track: Option<i64>, keep_sub_style: bool) {
        self.shared.recast(audio_track, sub_track, keep_sub_style);
    }

    pub fn stop(&self) {
        self.shared.stop();
    }

    /// Another file is being opened: stops the TV and ends the cast mode (resuming as it was).
    pub fn leave(&self) {
        self.shared.leave();
    }

    pub fn play(&self) {
        self.shared.play();
    }

    pub fn pause(&self) {
        self.shared.pause();
    }

    pub fn toggle_pause(&self) {
        self.shared.toggle_pause();
    }

    pub fn seek(&self, secs: f64) {
        self.shared.seek(secs);
    }

    pub fn set_volume(&self, volume: f64) {
        self.shared.set_volume(volume);
    }

    pub fn toggle_mute(&self) {
        self.shared.toggle_mute();
    }

    /// Stops the TV and closes everything, waiting a few seconds at most. Call before the process exits.
    pub fn shutdown(&self) {
        self.shared.shutdown();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn snapshots_are_numbered_under_the_lock_so_the_observer_can_drop_stale_ones() {
        struct Quiet;
        impl CastObserver for Quiet {
            fn on_snapshot(&self, _: CastSnapshot) {}
            fn on_notice(&self, _: CastNotice) {}
            fn on_left(&self, _: CastLeft) {}
            fn on_known_tvs(&self, _: Vec<KnownTv>) {}
        }
        let shared = Shared::new(Arc::new(Quiet), PathBuf::from("/nonexistent"), Box::new(Vec::new));
        let runs: Vec<Vec<u64>> = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..6).map(|_| scope.spawn(|| (0..200).map(|_| shared.snapshot().seq).collect::<Vec<u64>>())).collect();
            workers.into_iter().map(|w| w.join().unwrap()).collect()
        });
        // Each thread sees its own snapshots in increasing order, and no number is given twice.
        assert!(runs.iter().all(|r| r.windows(2).all(|w| w[0] < w[1])));
        let mut all: Vec<u64> = runs.into_iter().flatten().collect();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), 1200);
        // A leave is numbered from the same counter, so it orders against the snapshots around it.
        let mut state = shared.lock();
        assert!(shared.end_cast(&mut state, CastResume::Restore, 0.0, None, false).is_none(), "nothing to leave");
        drop(state);
        assert_eq!(shared.snapshot().seq, 1201);
    }

    use super::*;

    fn adapter(name: &str, flags: &[&str], addresses: &[&str]) -> AdapterInfo {
        AdapterInfo {
            name: name.into(),
            up: !flags.contains(&"down"),
            loopback: flags.contains(&"loopback"),
            point_to_point: flags.contains(&"p2p"),
            addresses: addresses.iter().map(|a| a.parse().unwrap()).collect(),
        }
    }

    #[test]
    fn adapters_keep_real_lan_interfaces_only() {
        let adapters = vec![
            adapter("en0", &[], &["192.168.50.218", "169.254.3.4"]),
            adapter("en7", &[], &["10.0.0.7"]),
            adapter("lo0", &["loopback"], &["127.0.0.1"]),
            adapter("utun4", &["p2p"], &["10.5.0.2"]),
            adapter("bridge100", &[], &["192.168.64.1"]),
            adapter("vmnet8", &[], &["192.168.80.1"]),
            adapter("awdl0", &[], &["192.168.9.9"]),
            adapter("en1", &["down"], &["192.168.1.5"]),
            adapter("en", &[], &["192.168.7.7"]),
            adapter("en0x", &[], &["192.168.7.8"]),
        ];
        assert_eq!(usable_addresses(&adapters), vec![ip("192.168.50.218"), ip("10.0.0.7")]);
    }

    #[test]
    fn only_private_ranges_are_searched() {
        let adapters = vec![adapter(
            "en0",
            &[],
            &["8.8.8.8", "172.16.0.9", "172.31.255.1", "172.32.0.1", "100.64.0.1", "10.1.1.1", "192.168.0.2", "10.1.1.1"],
        )];
        assert_eq!(usable_addresses(&adapters), vec![ip("172.16.0.9"), ip("172.31.255.1"), ip("10.1.1.1"), ip("192.168.0.2")]);
        assert!(usable_addresses(&[]).is_empty());
    }

    #[test]
    fn this_mac_lists_its_interfaces_without_failing() {
        let adapters = local_adapters();
        assert!(adapters.iter().any(|a| a.loopback), "the loopback interface is always there: {adapters:?}");
        let _ = usable_addresses(&adapters);
    }

    fn ip(s: &str) -> Ipv4Addr {
        s.parse().unwrap()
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
            av_transport: lc::cast::dlna::ServiceInfo { service_type: String::new(), control_url: String::new() },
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

    fn tv(udn: &str, location: &str) -> CoreKnownTv {
        CoreKnownTv { location: location.into(), udn: udn.into(), name: udn.into() }
    }

    #[test]
    fn a_tv_missing_from_the_search_is_listed_when_its_probe_answers() {
        let known = vec![tv("u1", "http://10.0.0.9:1819/")];
        let (devices, list) = merge_found(Vec::new(), vec![found("u1", "LG", "http://10.0.0.9:1819/")], &known);
        assert_eq!(devices.len(), 1);
        assert_eq!(list, vec![CoreKnownTv { location: "http://10.0.0.9:1819/".into(), udn: "u1".into(), name: "LG".into() }]);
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
        assert_eq!((m.phase(), m.position(), m.duration()), (CastPhase::Connecting, 12.0, Some(100.0)));
        m.started(t);
        assert_eq!(m.phase(), CastPhase::Waiting);
        assert!(m.on_tv(Tv::State(TransportState::Transitioning), t).is_empty());
        assert_eq!(m.phase(), CastPhase::Waiting);
        m.on_tv(Tv::State(TransportState::Playing), t);
        assert_eq!(m.phase(), CastPhase::Playing);
        m.on_tv(Tv::State(TransportState::Paused), t);
        assert_eq!(m.phase(), CastPhase::Paused);
        m.on_tv(Tv::Position(Some(30.5), Some(120.0)), t);
        assert_eq!((m.position(), m.duration()), (30.5, Some(120.0)));
    }

    #[test]
    fn four_seconds_of_transitioning_after_the_load_ask_to_accept_once() {
        let t = Instant::now();
        let mut m = Machine::new(0.0, 100.0);
        m.started(t);
        m.on_tv(Tv::State(TransportState::Transitioning), t + Duration::from_millis(500));
        assert!(m.tick(t + Duration::from_secs(3)).is_empty());
        assert_eq!(m.tick(t + Duration::from_secs(4)), vec![Effect::Hint(CastNotice::AcceptHint)]);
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
        assert_eq!(m.phase(), CastPhase::Playing);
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
        assert_eq!(m.phase(), CastPhase::Waiting);
        assert_eq!(m.tick(t + ACCEPT_HINT_AFTER), vec![Effect::Hint(CastNotice::AcceptHint)]);
        m.on_tv(Tv::Loaded, t);
        m.started(t + Duration::from_secs(5));
        assert_eq!(m.phase(), CastPhase::Playing);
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
        assert_eq!(m.on_tv(Tv::NoConnection, t), vec![Effect::Hint(CastNotice::NoConnection)]);
        assert_eq!(m.phase(), CastPhase::Error);
        m.on_tv(Tv::State(TransportState::Playing), t);
        assert_eq!(m.phase(), CastPhase::Playing, "it recovers when the TV plays");
        assert_eq!(m.on_tv(Tv::SubtitleUnavailable, t), vec![Effect::Hint(CastNotice::SubtitleUnavailable)]);
    }

    #[test]
    fn lossy_hdr_conversions_warn_about_colors() {
        use lc::cast::Hdr;
        assert_eq!(plan_notice(&[Reason::AudioTrackNotDefault, Reason::HdrToneMapClipped(Hdr::Hdr10)]), Some(CastNotice::ColorsDiffer));
        assert_eq!(plan_notice(&[Reason::HdrToneMapFlat(Hdr::Hlg)]), Some(CastNotice::ColorsDiffer));
        assert_eq!(plan_notice(&[Reason::HdrToneMapped(Hdr::Hdr10), Reason::ImageSubtitles]), None);
        assert_eq!(plan_notice(&[]), None);
    }
}
