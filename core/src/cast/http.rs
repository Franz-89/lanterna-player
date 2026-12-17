//! HTTP server that serves the cast media (file, sidecar subtitle, cover, live stream) to the TV.
//!
//! Design: std only, one thread per connection (at most [`MAX_CONNECTIONS`]), `Connection: close`
//! after every response. Every URL is `/<token>/...` with a random per-server token, and only the
//! peers listed in [`ServerConfig::allowed_peers`] are served.

use std::collections::HashMap;
use std::collections::hash_map::RandomState;
use std::fs::File;
use std::hash::{BuildHasher, Hasher};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::error::{CoreError, Result};

/// Maximum number of simultaneous connections; extra ones get 503.
pub const MAX_CONNECTIONS: usize = 8;
/// Copy buffer size.
const BUF_SIZE: usize = 256 * 1024;
/// A hint older than this is ignored.
pub const HINT_WINDOW: Duration = Duration::from_secs(3);
const MAX_REQUEST_HEAD: usize = 16 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const WRITE_TIMEOUT: Duration = Duration::from_secs(120);

pub(crate) const FEATURES_FILE: &str = "DLNA.ORG_OP=01;DLNA.ORG_CI=0;DLNA.ORG_FLAGS=01700000000000000000000000000000";
/// DLNA features of a live MPEG-TS video stream (byte seeking on an estimated length).
pub(crate) const FEATURES_LIVE: &str = "DLNA.ORG_PN=MPEG_TS_HD_NA;DLNA.ORG_OP=01;DLNA.ORG_CI=1;DLNA.ORG_FLAGS=01700000000000000000000000000000";
/// DLNA features of a live AAC (ADTS) audio stream: no profile name, only byte seeking.
pub(crate) const FEATURES_LIVE_AUDIO: &str = "DLNA.ORG_OP=01;DLNA.ORG_CI=1;DLNA.ORG_FLAGS=01700000000000000000000000000000";

/// Live requests starting from this share of the estimated length (percent) look like the TV probing
/// the end of the stream (the LG asks for `bytes=90%-` right after the start).
pub(crate) const PROBE_ZONE_PERCENT: u64 = 85;
/// A probe-like request waits this long (watching the connection) before the producer is started: the
/// TV usually closes the probe within that time, and then nothing is ever started.
pub const PROBE_GRACE: Duration = Duration::from_millis(400);
/// A fresh seek hint is taken by a request in the probe zone only if it is this close to the hinted
/// position (percent of the estimated length).
const HINT_MATCH_PERCENT: f64 = 3.0;

/// Full URL of a served resource.
pub type Url = String;

/// Server settings.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    /// Local address to bind (port is always ephemeral).
    pub bind_ip: IpAddr,
    /// Only these peers are served; everybody else gets 403.
    pub allowed_peers: Vec<IpAddr>,
}

/// A subtitle served next to the media (SRT, UTF-8, in memory).
#[derive(Debug, Clone)]
pub struct SidecarSub {
    pub srt: Vec<u8>,
}

/// A source of a live (transcoded) stream. `open(start)` starts producing bytes from `start`
/// seconds; dropping the returned reader must stop the producer.
pub trait LiveSource: Send + Sync {
    fn open(&self, start: f64) -> io::Result<Box<dyn Read + Send>>;
}

/// The local address on the interface that routes to `peer` (no packet is sent).
pub fn local_ip_towards(peer: IpAddr) -> io::Result<IpAddr> {
    let any: IpAddr = if peer.is_ipv4() { Ipv4Addr::UNSPECIFIED.into() } else { Ipv6Addr::UNSPECIFIED.into() };
    let sock = UdpSocket::bind((any, 0))?;
    sock.connect((peer, 1900))?;
    Ok(sock.local_addr()?.ip())
}

// ---------------------------------------------------------------------------------------------
// Pure helpers (unit tested)
// ---------------------------------------------------------------------------------------------

/// A parsed `Range` header (single range).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RangeSpec {
    /// `a-`
    From(u64),
    /// `a-b` (inclusive, `b >= a`)
    FromTo(u64, u64),
    /// `-n`
    Suffix(u64),
}

/// Parses `bytes=...`. Several ranges: the first one is used. Anything invalid: `None` (the
/// caller then ignores the header and answers 200 with the whole resource, as RFC 9110 allows).
pub(crate) fn parse_range(value: &str) -> Option<RangeSpec> {
    let v = value.trim();
    let (unit, rest) = v.split_once('=')?;
    if !unit.trim().eq_ignore_ascii_case("bytes") {
        return None;
    }
    let first = rest.split(',').next()?.trim();
    let (a, b) = first.split_once('-')?;
    let (a, b) = (a.trim(), b.trim());
    match (a.is_empty(), b.is_empty()) {
        (true, true) => None,
        (true, false) => Some(RangeSpec::Suffix(b.parse().ok()?)),
        (false, true) => Some(RangeSpec::From(a.parse().ok()?)),
        (false, false) => {
            let (a, b): (u64, u64) = (a.parse().ok()?, b.parse().ok()?);
            if b < a { None } else { Some(RangeSpec::FromTo(a, b)) }
        }
    }
}

/// Resolves a range against a resource of `total` bytes: inclusive `(first, last)`, or `None`
/// when unsatisfiable (416).
pub(crate) fn resolve_range(spec: RangeSpec, total: u64) -> Option<(u64, u64)> {
    if total == 0 {
        return None;
    }
    match spec {
        RangeSpec::From(a) if a < total => Some((a, total - 1)),
        RangeSpec::FromTo(a, b) if a < total => Some((a, b.min(total - 1))),
        RangeSpec::Suffix(n) if n > 0 => Some((total.saturating_sub(n), total - 1)),
        _ => None,
    }
}

/// Start byte of a live request: `None` = unsatisfiable. The end of the range is ignored for live
/// streams (the answer always runs to the estimated end).
pub(crate) fn live_start(range: Option<RangeSpec>, est_len: u64) -> Option<(u64, bool)> {
    match range {
        None => Some((0, false)),
        Some(RangeSpec::From(a)) | Some(RangeSpec::FromTo(a, _)) => (a < est_len).then_some((a, true)),
        Some(RangeSpec::Suffix(n)) => (n > 0 && est_len > 0).then(|| (est_len.saturating_sub(n), true)),
    }
}

/// True when a live request starts within the last 1 % of the estimated length.
pub(crate) fn is_tail_probe(start: u64, est_len: u64) -> bool {
    est_len > 0 && start.saturating_mul(100) >= est_len.saturating_mul(99)
}

/// True when a live request starts in the last part of the stream, where the TV probes the end.
pub(crate) fn is_probe_zone(start: u64, est_len: u64) -> bool {
    est_len > 0 && start.saturating_mul(100) >= est_len.saturating_mul(PROBE_ZONE_PERCENT)
}

/// Whether a request for byte `start` is the answer to a seek that Lanterna sent to `hint_t`: its byte
/// position is within [`HINT_MATCH_PERCENT`] of where that time maps.
pub(crate) fn hint_matches(hint_t: f64, duration: f64, est_len: u64, start: u64) -> bool {
    if duration <= 0.0 || est_len == 0 {
        return false;
    }
    let hinted = hint_t.clamp(0.0, duration) / duration * est_len as f64;
    (start as f64 - hinted).abs() <= est_len as f64 * HINT_MATCH_PERCENT / 100.0
}

/// Maps a start byte to a time. A hint younger than [`HINT_WINDOW`] (`hint_age`) wins.
pub(crate) fn offset_to_time(duration: f64, est_len: u64, start: u64, hint: Option<(f64, Duration)>) -> f64 {
    if let Some((t, age)) = hint
        && age < HINT_WINDOW
    {
        return t.max(0.0);
    }
    if est_len == 0 {
        return 0.0;
    }
    (duration * start as f64 / est_len as f64).clamp(0.0, duration.max(0.0))
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        206 => "Partial Content",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        416 => "Range Not Satisfiable",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Unknown",
    }
}

/// Answers `status` and closes without serving. The request is drained first (at most 16 KiB, 100 ms):
/// closing a socket with unread data makes Windows send a reset, and the client can lose the answer.
fn refuse(mut stream: TcpStream, status: u16) {
    let _ = stream.write_all(&build_head(status, &[("Content-Length", "0".into())]));
    let _ = stream.shutdown(Shutdown::Write);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
    let mut buf = [0u8; 4096];
    let mut left: usize = 16 * 1024;
    while left > 0 {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => left = left.saturating_sub(n),
        }
    }
}

/// Serialises a status line and headers (`Connection: close` is always added).
pub(crate) fn build_head(status: u16, headers: &[(&str, String)]) -> Vec<u8> {
    let mut s = format!("HTTP/1.1 {status} {}\r\n", reason(status));
    for (k, v) in headers {
        s.push_str(k);
        s.push_str(": ");
        s.push_str(v);
        s.push_str("\r\n");
    }
    s.push_str("Connection: close\r\n\r\n");
    s.into_bytes()
}

fn peer_allowed(allowed: &[IpAddr], ip: IpAddr) -> bool {
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(ip),
        v4 => v4,
    };
    allowed.contains(&ip)
}

fn random_token() -> String {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let local = 0u8;
    let mut out = String::with_capacity(32);
    for i in 0..2u64 {
        // RandomState carries per-process OS-seeded random keys.
        let mut h = RandomState::new().build_hasher();
        h.write_u128(nanos);
        h.write_u64(i);
        h.write_u32(std::process::id());
        h.write_usize(&local as *const u8 as usize);
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

fn safe_ext(path: &Path, default: &str) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .filter(|e| !e.is_empty() && e.len() <= 8 && e.bytes().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or_else(|| default.to_string())
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------------------------------------------------------------------------------------------
// Server
// ---------------------------------------------------------------------------------------------

#[derive(Clone)]
enum MediaKind {
    File(PathBuf),
    Live { source: Arc<dyn LiveSource>, est_len: u64, duration: f64, features: &'static str },
}

#[derive(Clone)]
struct Media {
    rel: String,
    mime: String,
    kind: MediaKind,
    caption: Option<Url>,
    cancel: Arc<AtomicBool>,
}

#[derive(Clone)]
struct Blob {
    rel: String,
    mime: String,
    bytes: Arc<Vec<u8>>,
}

#[derive(Default)]
struct State {
    media: Option<Media>,
    sub: Option<Blob>,
    cover: Option<Blob>,
    hint: Option<(f64, Instant)>,
}

type ConnEntry = (TcpStream, Option<Arc<AtomicBool>>);

struct Inner {
    token: String,
    base: String,
    addr: SocketAddr,
    allowed: Vec<IpAddr>,
    stopping: AtomicBool,
    active: AtomicUsize,
    next_id: AtomicU64,
    next_n: AtomicU64,
    /// Connections accepted from allowed peers (any request counts, valid or not).
    requests: AtomicU64,
    state: Mutex<State>,
    /// Open connections (for shutdown) with the cancel flag of the resource they stream.
    conns: Mutex<HashMap<u64, ConnEntry>>,
}

impl Inner {
    /// Marks the resource as gone and closes the connections that stream it.
    fn cancel(&self, flag: &Arc<AtomicBool>) {
        flag.store(true, Ordering::SeqCst);
        for (stream, f) in lock(&self.conns).values() {
            if f.as_ref().is_some_and(|f| Arc::ptr_eq(f, flag)) {
                let _ = stream.shutdown(Shutdown::Both);
            }
        }
    }

    fn url(&self, rel: &str) -> Url {
        format!("{}/{}", self.base, rel)
    }

    fn rel(&self, kind: &str, ext: &str) -> String {
        let n = self.next_n.fetch_add(1, Ordering::SeqCst) + 1;
        format!("{}/{kind}/{n}.{ext}", self.token)
    }
}

/// The running server. Dropping it stops it.
pub struct CastServer {
    inner: Arc<Inner>,
    listener: Mutex<Option<JoinHandle<()>>>,
}

impl CastServer {
    /// Binds `bind_ip:0` and starts accepting.
    pub fn start(config: ServerConfig) -> Result<CastServer> {
        let listener = TcpListener::bind((config.bind_ip, 0))?;
        let addr = listener.local_addr()?;
        let host = match addr.ip() {
            IpAddr::V6(v6) => format!("[{v6}]"),
            v4 => v4.to_string(),
        };
        let inner = Arc::new(Inner {
            token: random_token(),
            base: format!("http://{host}:{}", addr.port()),
            addr,
            allowed: config.allowed_peers,
            stopping: AtomicBool::new(false),
            active: AtomicUsize::new(0),
            next_id: AtomicU64::new(0),
            next_n: AtomicU64::new(0),
            requests: AtomicU64::new(0),
            state: Mutex::new(State::default()),
            conns: Mutex::new(HashMap::new()),
        });
        let inner2 = inner.clone();
        let handle = thread::Builder::new()
            .name("cast-http-accept".into())
            .spawn(move || accept_loop(listener, inner2))
            .map_err(|e| CoreError::Io(e.to_string()))?;
        log::info!("cast http server listening on {}", inner.base);
        Ok(CastServer { inner, listener: Mutex::new(Some(handle)) })
    }

    /// Base URL (`http://ip:port`).
    pub fn base_url(&self) -> &str {
        &self.inner.base
    }

    /// How many connections the allowed peers have opened since the server started. It only grows,
    /// so a caller can tell whether the TV has asked for anything since a given moment.
    pub fn requests_served(&self) -> u64 {
        self.inner.requests.load(Ordering::SeqCst)
    }

    /// Serves a file with byte ranges, replacing the current media (and its subtitle).
    pub fn set_file(&self, path: impl AsRef<Path>, mime: &str, subtitle: Option<SidecarSub>) -> Url {
        let path = path.as_ref().to_path_buf();
        let rel = self.inner.rel("media", &safe_ext(&path, "bin"));
        self.install_media(rel, mime, MediaKind::File(path), subtitle)
    }

    /// Serves a live stream with an estimated length (see module docs), replacing the current media.
    pub fn set_live(
        &self,
        source: Box<dyn LiveSource>,
        mime: &str,
        est_len: u64,
        duration: f64,
        subtitle: Option<SidecarSub>,
    ) -> Url {
        self.set_live_with(source, mime, FEATURES_LIVE, est_len, duration, subtitle)
    }

    /// Like [`CastServer::set_live`] with the `contentFeatures.dlna.org` value of the stream (for instance
    /// an audio stream, which has no MPEG-TS profile name).
    pub(crate) fn set_live_with(
        &self,
        source: Box<dyn LiveSource>,
        mime: &str,
        features: &'static str,
        est_len: u64,
        duration: f64,
        subtitle: Option<SidecarSub>,
    ) -> Url {
        let ext = if features == FEATURES_LIVE_AUDIO { "aac" } else { "ts" };
        let rel = self.inner.rel("stream", ext);
        let kind = MediaKind::Live { source: Arc::from(source), est_len, duration, features };
        self.install_media(rel, mime, kind, subtitle)
    }

    /// Serves the cover (album art), replacing the previous one.
    pub fn set_cover(&self, bytes: Vec<u8>, mime: &str) -> Url {
        let ext = if mime.contains("png") { "png" } else { "jpg" };
        let rel = self.inner.rel("cover", ext);
        let blob = Blob { rel: rel.clone(), mime: mime.to_string(), bytes: Arc::new(bytes) };
        lock(&self.inner.state).cover = Some(blob);
        self.inner.url(&rel)
    }

    /// URL of the current sidecar subtitle, if any.
    pub fn subtitle_url(&self) -> Option<Url> {
        lock(&self.inner.state).sub.as_ref().map(|s| self.inner.url(&s.rel))
    }

    /// Tells the server that Lanterna itself just asked the TV to seek to `t` seconds, so the next
    /// live request (within [`HINT_WINDOW`]) starts there instead of at the byte-proportional time.
    pub fn seek_hint(&self, t: f64) {
        lock(&self.inner.state).hint = Some((t, Instant::now()));
    }

    /// Removes every resource; requests for them get 404 and running streams are closed.
    pub fn clear(&self) {
        let old = {
            let mut st = lock(&self.inner.state);
            st.sub = None;
            st.cover = None;
            st.hint = None;
            st.media.take()
        };
        if let Some(m) = old {
            self.inner.cancel(&m.cancel);
        }
    }

    /// Stops the listener, closes the active streams and waits for the listener thread.
    pub fn stop(&self) {
        if self.inner.stopping.swap(true, Ordering::SeqCst) {
            return;
        }
        self.clear();
        // Wake the accept loop.
        let wake = if self.inner.addr.ip().is_unspecified() {
            SocketAddr::new(Ipv4Addr::LOCALHOST.into(), self.inner.addr.port())
        } else {
            self.inner.addr
        };
        let _ = TcpStream::connect_timeout(&wake, Duration::from_secs(1));
        for (stream, _) in lock(&self.inner.conns).values() {
            let _ = stream.shutdown(Shutdown::Both);
        }
        if let Some(h) = lock(&self.listener).take() {
            let _ = h.join();
        }
        log::info!("cast http server stopped");
    }

    fn install_media(&self, rel: String, mime: &str, kind: MediaKind, subtitle: Option<SidecarSub>) -> Url {
        let inner = &self.inner;
        let sub = subtitle.map(|s| Blob { rel: inner.rel("sub", "srt"), mime: "text/srt;charset=utf-8".into(), bytes: Arc::new(s.srt) });
        let media = Media {
            rel: rel.clone(),
            mime: mime.to_string(),
            kind,
            caption: sub.as_ref().map(|s| inner.url(&s.rel)),
            cancel: Arc::new(AtomicBool::new(false)),
        };
        let old = {
            let mut st = lock(&inner.state);
            st.sub = sub;
            st.hint = None;
            st.media.replace(media)
        };
        if let Some(m) = old {
            inner.cancel(&m.cancel);
        }
        inner.url(&rel)
    }
}

impl Drop for CastServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn accept_loop(listener: TcpListener, inner: Arc<Inner>) {
    for conn in listener.incoming() {
        if inner.stopping.load(Ordering::SeqCst) {
            break;
        }
        let stream = match conn {
            Ok(s) => s,
            Err(e) => {
                log::debug!("cast http accept failed: {e}");
                continue;
            }
        };
        let Ok(peer) = stream.peer_addr() else { continue };
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
        if !peer_allowed(&inner.allowed, peer.ip()) {
            log::warn!("cast http: refused connection from {} (403)", peer.ip());
            refuse(stream, 403);
            continue;
        }
        inner.requests.fetch_add(1, Ordering::SeqCst);
        if inner.active.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
            inner.active.fetch_sub(1, Ordering::SeqCst);
            log::warn!("cast http: too many connections, {} gets 503", peer.ip());
            refuse(stream, 503);
            continue;
        }
        let id = inner.next_id.fetch_add(1, Ordering::SeqCst);
        if let Ok(clone) = stream.try_clone() {
            lock(&inner.conns).insert(id, (clone, None));
        }
        let inner2 = inner.clone();
        let spawned = thread::Builder::new().name("cast-http-conn".into()).spawn(move || {
            handle_connection(&inner2, id, stream, peer);
            lock(&inner2.conns).remove(&id);
            inner2.active.fetch_sub(1, Ordering::SeqCst);
        });
        if spawned.is_err() {
            lock(&inner.conns).remove(&id);
            inner.active.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

struct Request {
    method: String,
    path: String,
    range: Option<String>,
}

fn read_request(stream: &mut TcpStream) -> io::Result<Request> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            buf.truncate(pos);
            break;
        }
        if buf.len() > MAX_REQUEST_HEAD {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "request head too large"));
        }
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "closed before the request"));
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let text = String::from_utf8_lossy(&buf);
    let mut lines = text.split("\r\n");
    let mut first = lines.next().unwrap_or("").split_whitespace();
    let (Some(method), Some(target)) = (first.next(), first.next()) else {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "bad request line"));
    };
    let path = target.split('?').next().unwrap_or("").to_string();
    let mut range = None;
    for l in lines {
        if let Some((k, v)) = l.split_once(':')
            && k.trim().eq_ignore_ascii_case("range")
        {
            range = Some(v.trim().to_string());
        }
    }
    Ok(Request { method: method.to_string(), path, range })
}

/// What happened on a connection, for the log line.
struct Outcome {
    status: u16,
    bytes: u64,
}

fn handle_connection(inner: &Arc<Inner>, id: u64, mut stream: TcpStream, peer: SocketAddr) {
    let started = Instant::now();
    let _ = stream.set_read_timeout(Some(REQUEST_TIMEOUT));
    let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
    let req = match read_request(&mut stream) {
        Ok(r) => r,
        Err(e) => {
            log::debug!("cast http {}: no valid request: {e}", peer.ip());
            let _ = stream.write_all(&build_head(400, &[("Content-Length", "0".into())]));
            return;
        }
    };
    let (out, shown) = route(inner, id, &mut stream, &req);
    log::info!(
        "cast http {} {} {} range={} -> {} {}B {}ms",
        peer.ip(),
        req.method,
        shown,
        req.range.as_deref().unwrap_or("-"),
        out.status,
        out.bytes,
        started.elapsed().as_millis()
    );
    let _ = stream.shutdown(Shutdown::Both);
}

fn simple(stream: &mut TcpStream, status: u16, extra: &[(&str, String)]) -> Outcome {
    let mut h: Vec<(&str, String)> = vec![("Content-Length", "0".into())];
    h.extend_from_slice(extra);
    let _ = stream.write_all(&build_head(status, &h));
    Outcome { status, bytes: 0 }
}

/// Returns the outcome and the path to show in the log (token removed).
fn route(inner: &Arc<Inner>, id: u64, stream: &mut TcpStream, req: &Request) -> (Outcome, String) {
    let head_only = match req.method.as_str() {
        "GET" => false,
        "HEAD" => true,
        _ => return (simple(stream, 405, &[("Allow", "GET, HEAD".into())]), req.path.clone()),
    };
    let trimmed = req.path.trim_start_matches('/');
    let Some((token, rest)) = trimmed.split_once('/') else {
        return (simple(stream, 404, &[]), "-".into());
    };
    if token != inner.token {
        return (simple(stream, 404, &[]), "-".into());
    }
    let full = format!("{token}/{rest}");
    let (media, sub, cover) = {
        let st = lock(&inner.state);
        (st.media.clone(), st.sub.clone(), st.cover.clone())
    };
    if let Some(m) = media.filter(|m| m.rel == full) {
        // Register the stream so a replacement can close it; refuse if already replaced.
        if let Some(entry) = lock(&inner.conns).get_mut(&id) {
            entry.1 = Some(m.cancel.clone());
        }
        if m.cancel.load(Ordering::SeqCst) {
            return (simple(stream, 404, &[]), rest.to_string());
        }
        let out = match &m.kind {
            MediaKind::File(path) => serve_file(stream, &m, path, head_only, req.range.as_deref()),
            MediaKind::Live { source, est_len, duration, features } => {
                serve_live(inner, stream, &m, source, (*est_len, *duration, features), head_only, req.range.as_deref())
            }
        };
        return (out, rest.to_string());
    }
    for blob in [sub, cover].into_iter().flatten() {
        if blob.rel == full {
            let h = [
                ("Content-Type", blob.mime.clone()),
                ("Content-Length", blob.bytes.len().to_string()),
            ];
            let _ = stream.write_all(&build_head(200, &h));
            let mut sent = 0;
            if !head_only && stream.write_all(&blob.bytes).is_ok() {
                sent = blob.bytes.len() as u64;
            }
            return (Outcome { status: 200, bytes: sent }, rest.to_string());
        }
    }
    (simple(stream, 404, &[]), rest.to_string())
}

fn media_headers(m: &Media, features: &str, len: u64, content_range: Option<String>) -> Vec<(&'static str, String)> {
    let mut h = vec![
        ("Content-Type", m.mime.clone()),
        ("Accept-Ranges", "bytes".into()),
        ("Content-Length", len.to_string()),
        ("transferMode.dlna.org", "Streaming".into()),
        ("contentFeatures.dlna.org", features.into()),
    ];
    if let Some(cr) = content_range {
        h.push(("Content-Range", cr));
    }
    if let Some(c) = &m.caption {
        h.push(("CaptionInfo.sec", c.clone()));
    }
    h
}

fn is_disconnect(e: &io::Error) -> bool {
    use io::ErrorKind::*;
    matches!(e.kind(), BrokenPipe | ConnectionReset | ConnectionAborted | TimedOut | WouldBlock | NotConnected | UnexpectedEof)
}

/// Copies at most `len` bytes; returns the bytes sent. A client disconnect is normal (debug log).
fn copy_body(out: &mut TcpStream, reader: &mut dyn Read, len: u64, cancel: &AtomicBool) -> u64 {
    let mut buf = vec![0u8; BUF_SIZE];
    let mut sent = 0u64;
    while sent < len && !cancel.load(Ordering::SeqCst) {
        let want = ((len - sent) as usize).min(BUF_SIZE);
        let n = match reader.read(&mut buf[..want]) {
            Ok(0) => break, // the source ended early: just close
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => {
                log::warn!("cast http: source read failed: {e}");
                break;
            }
        };
        if let Err(e) = out.write_all(&buf[..n]) {
            if is_disconnect(&e) {
                log::debug!("cast http: client disconnected: {e}");
            } else {
                log::warn!("cast http: write failed: {e}");
            }
            break;
        }
        sent += n as u64;
    }
    sent
}

fn serve_file(stream: &mut TcpStream, m: &Media, path: &Path, head_only: bool, range: Option<&str>) -> Outcome {
    let mut file = match File::open(path) {
        Ok(f) => f,
        Err(e) => {
            log::warn!("cast http: cannot open {}: {e}", path.display());
            return simple(stream, 404, &[]);
        }
    };
    let total = match file.metadata() {
        Ok(md) => md.len(),
        Err(_) => return simple(stream, 500, &[]),
    };
    let (status, first, len, cr) = match range.and_then(parse_range) {
        None => (200, 0, total, None),
        Some(spec) => match resolve_range(spec, total) {
            Some((a, b)) => (206, a, b - a + 1, Some(format!("bytes {a}-{b}/{total}"))),
            None => return simple(stream, 416, &[("Content-Range", format!("bytes */{total}"))]),
        },
    };
    if stream.write_all(&build_head(status, &media_headers(m, FEATURES_FILE, len, cr))).is_err() {
        return Outcome { status, bytes: 0 };
    }
    if head_only || len == 0 || file.seek(SeekFrom::Start(first)).is_err() {
        return Outcome { status, bytes: 0 };
    }
    let bytes = copy_body(stream, &mut file, len, &m.cancel);
    Outcome { status, bytes }
}

/// Watches a connection for up to `grace`: true when the peer closed it (or it broke), false when it is
/// still open at the end or the resource was cancelled. Nothing is read from it (a peeked byte stays).
fn peer_closes_within(stream: &mut TcpStream, grace: Duration, cancel: &AtomicBool) -> bool {
    let step = Duration::from_millis(25);
    let end = Instant::now() + grace;
    let _ = stream.set_read_timeout(Some(step));
    let mut probe = [0u8; 1];
    let closed = loop {
        match stream.peek(&mut probe) {
            Ok(0) => break true,
            Ok(_) => break false, // more data from the TV (pipelined request): not a close
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {}
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => break true,
        }
        if cancel.load(Ordering::SeqCst) || Instant::now() >= end {
            break false;
        }
    };
    let _ = stream.set_read_timeout(Some(REQUEST_TIMEOUT));
    closed
}

fn serve_live(
    inner: &Arc<Inner>,
    stream: &mut TcpStream,
    m: &Media,
    source: &Arc<dyn LiveSource>,
    (est_len, duration, features): (u64, f64, &'static str),
    head_only: bool,
    range: Option<&str>,
) -> Outcome {
    let Some((start, partial)) = live_start(range.and_then(parse_range), est_len) else {
        return simple(stream, 416, &[("Content-Range", format!("bytes */{est_len}"))]);
    };
    let len = est_len - start;
    let (status, cr) = if partial {
        (206, Some(format!("bytes {start}-{}/{est_len}", est_len - 1)))
    } else {
        (200, None)
    };
    if stream.write_all(&build_head(status, &media_headers(m, features, len, cr))).is_err() {
        return Outcome { status, bytes: 0 };
    }
    // Tail probe: the TV reads the very end of the file to find the duration/index. Answer with the
    // declared range headers but send nothing and do not start the producer.
    if head_only || len == 0 || is_tail_probe(start, est_len) {
        return Outcome { status, bytes: 0 };
    }
    // A seek hint belongs to the request it was made for. A request in the probe zone that is not near
    // the hinted position is not that seek (it is the TV's end probe): it must not take the hint.
    let probe_zone = is_probe_zone(start, est_len);
    let hint = {
        let mut st = lock(&inner.state);
        match st.hint {
            Some((t, at)) if at.elapsed() < HINT_WINDOW && (!probe_zone || hint_matches(t, duration, est_len, start)) => {
                st.hint.take().map(|(t, at)| (t, at.elapsed()))
            }
            _ => None,
        }
    };
    if probe_zone && hint.is_none() {
        // Probably the end probe: the TV closes it within a moment, so do not start the producer yet.
        if peer_closes_within(stream, PROBE_GRACE, &m.cancel) {
            log::debug!("cast http: end probe from byte {start} closed by the TV, producer not started");
            return Outcome { status, bytes: 0 };
        }
    }
    let t = offset_to_time(duration, est_len, start, hint);
    let mut reader = match source.open(t) {
        Ok(r) => r,
        Err(e) => {
            log::warn!("cast http: cannot open the live source at {t:.1}s: {e}");
            return Outcome { status, bytes: 0 };
        }
    };
    log::debug!("cast http: live stream from byte {start} = {t:.1}s");
    let bytes = copy_body(stream, reader.as_mut(), len, &m.cancel);
    drop(reader); // kills the producer
    Outcome { status, bytes }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_forms() {
        assert_eq!(parse_range("bytes=5-"), Some(RangeSpec::From(5)));
        assert_eq!(parse_range("bytes=5-9"), Some(RangeSpec::FromTo(5, 9)));
        assert_eq!(parse_range("bytes=-7"), Some(RangeSpec::Suffix(7)));
        assert_eq!(parse_range("Bytes= 0-0 "), Some(RangeSpec::FromTo(0, 0)));
    }

    #[test]
    fn range_invalid_and_multiple() {
        for bad in ["", "bytes=", "bytes=-", "bytes=9-5", "bytes=a-b", "items=0-1", "0-1"] {
            assert_eq!(parse_range(bad), None, "{bad}");
        }
        // Multiple ranges: the first one is used.
        assert_eq!(parse_range("bytes=0-1, 5-9"), Some(RangeSpec::FromTo(0, 1)));
    }

    #[test]
    fn range_resolution() {
        assert_eq!(resolve_range(RangeSpec::From(5), 10), Some((5, 9)));
        assert_eq!(resolve_range(RangeSpec::FromTo(5, 99), 10), Some((5, 9)));
        assert_eq!(resolve_range(RangeSpec::Suffix(3), 10), Some((7, 9)));
        assert_eq!(resolve_range(RangeSpec::Suffix(30), 10), Some((0, 9)));
        assert_eq!(resolve_range(RangeSpec::From(10), 10), None);
        assert_eq!(resolve_range(RangeSpec::Suffix(0), 10), None);
        assert_eq!(resolve_range(RangeSpec::From(0), 0), None);
    }

    #[test]
    fn live_start_forms() {
        assert_eq!(live_start(None, 1000), Some((0, false)));
        assert_eq!(live_start(Some(RangeSpec::From(10)), 1000), Some((10, true)));
        assert_eq!(live_start(Some(RangeSpec::FromTo(10, 20)), 1000), Some((10, true)));
        assert_eq!(live_start(Some(RangeSpec::Suffix(100)), 1000), Some((900, true)));
        assert_eq!(live_start(Some(RangeSpec::From(1000)), 1000), None);
    }

    #[test]
    fn offset_mapping_and_hint() {
        assert_eq!(offset_to_time(100.0, 1000, 500, None), 50.0);
        assert_eq!(offset_to_time(100.0, 1000, 0, None), 0.0);
        let fresh = Some((30.0, Duration::from_secs(1)));
        let stale = Some((30.0, Duration::from_secs(4)));
        assert_eq!(offset_to_time(100.0, 1000, 500, fresh), 30.0);
        assert_eq!(offset_to_time(100.0, 1000, 500, stale), 50.0);
        assert_eq!(offset_to_time(100.0, 0, 5, None), 0.0);
    }

    #[test]
    fn probe_zone_and_hint_matching() {
        assert!(is_probe_zone(850, 1000));
        assert!(is_probe_zone(900, 1000));
        assert!(!is_probe_zone(849, 1000));
        assert!(!is_probe_zone(0, 0));
        // A hint of 90 s on a 100 s stream is at 90 %: a request near that byte is the seek.
        assert!(hint_matches(90.0, 100.0, 1000, 900));
        assert!(hint_matches(90.0, 100.0, 1000, 925));
        assert!(!hint_matches(90.0, 100.0, 1000, 950));
        assert!(!hint_matches(10.0, 100.0, 1000, 900));
        assert!(!hint_matches(10.0, 0.0, 1000, 900));
    }

    #[test]
    fn tail_probe() {
        assert!(is_tail_probe(990, 1000));
        assert!(is_tail_probe(999, 1000));
        assert!(!is_tail_probe(989, 1000));
        assert!(!is_tail_probe(0, 0));
    }

    #[test]
    fn head_building() {
        let h = String::from_utf8(build_head(206, &[("Content-Length", "5".into())])).unwrap();
        assert!(h.starts_with("HTTP/1.1 206 Partial Content\r\n"));
        assert!(h.contains("Content-Length: 5\r\n"));
        assert!(h.ends_with("Connection: close\r\n\r\n"));
    }

    #[test]
    fn peer_filter() {
        let allowed = [IpAddr::from([192, 168, 1, 5])];
        assert!(peer_allowed(&allowed, IpAddr::from([192, 168, 1, 5])));
        assert!(!peer_allowed(&allowed, IpAddr::from([192, 168, 1, 6])));
        let mapped: IpAddr = "::ffff:192.168.1.5".parse().unwrap();
        assert!(peer_allowed(&allowed, mapped));
    }

    #[test]
    fn tokens_are_distinct_hex() {
        let (a, b) = (random_token(), random_token());
        assert_eq!(a.len(), 32);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }
}
