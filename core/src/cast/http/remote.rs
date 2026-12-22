//! Phone remote protocol and session lifetime on the shared LAN HTTP listener.

use super::*;
use crate::engine::player::PlaybackState;
use crate::media::commands::SPEEDS;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::fmt::Write as _;
use std::sync::{Condvar, Weak};
use subtle::ConstantTimeEq;

mod page;
pub mod qr;
mod rules;
#[cfg(test)]
mod tests;

pub use rules::{FileWatch, RemoteInput, TvView, volume_limit};

pub(super) const REQUEST_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_STREAMS: usize = 4;
const MAX_COMMANDS: usize = 32;
const MAX_WRONG_PEERS: usize = 128;
const WRONG_LIMIT: u8 = 6;
const WRONG_WINDOW: Duration = Duration::from_secs(30);
const HEARTBEAT: Duration = Duration::from_secs(2);
const MAX_THUMBNAIL: usize = 512 * 1024;
const CODE_LEN: usize = 32;

/// Scope for the advertised IPv4 address. A local browser may also use 127.0.0.1.
#[derive(Debug, Clone, Copy)]
pub struct RemoteNetwork {
    address: Ipv4Addr,
    mask: u32,
}

impl RemoteNetwork {
    pub fn new(address: Ipv4Addr, prefix: u8) -> Option<Self> {
        ((address.is_private() || address == Ipv4Addr::LOCALHOST) && (8..=32).contains(&prefix))
            .then(|| Self {
                address,
                mask: u32::MAX << (32 - prefix),
            })
    }

    /// The subnet the phones are offered: the first of `subnets` (the `(address, prefix length)`
    /// of the usable network interfaces, in the order the system lists them) that [`new`] accepts,
    /// or this computer alone (127.0.0.1) when none is.
    ///
    /// [`new`]: Self::new
    pub fn pick(subnets: impl IntoIterator<Item = (Ipv4Addr, u8)>) -> Self {
        subnets
            .into_iter()
            .find_map(|(address, prefix)| Self::new(address, prefix))
            .unwrap_or(Self {
                address: Ipv4Addr::LOCALHOST,
                mask: u32::MAX << 24,
            })
    }

    /// The address phones are told to connect to.
    pub fn address(self) -> Ipv4Addr {
        self.address
    }

    /// No network qualified: only a browser on this computer can reach the remote.
    pub fn is_this_computer_only(self) -> bool {
        self.address == Ipv4Addr::LOCALHOST
    }

    fn allows(self, local: IpAddr, peer: IpAddr) -> bool {
        let (IpAddr::V4(local), IpAddr::V4(peer)) = (local, peer) else {
            return false;
        };
        if local == Ipv4Addr::LOCALHOST {
            return peer.is_loopback();
        }
        local == self.address
            && peer.is_private()
            && (u32::from(local) & self.mask) == (u32::from(peer) & self.mask)
    }
}

#[derive(Debug, Copy, Clone, Deserialize, PartialEq)]
#[serde(
    tag = "command",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum RemoteCommand {
    PlayPause,
    SeekRelative(f64),
    SeekTo(f64),
    Volume(f64),
    Mute,
    Previous,
    Next,
    CycleAudio,
    CycleSubtitle,
    Audio(i64),
    Subtitle(Option<i64>),
    Speed(f64),
    Fullscreen,
    Skip,
}

impl RemoteCommand {
    fn valid(self) -> bool {
        match self {
            Self::SeekRelative(v) => (-600.0..=600.0).contains(&v),
            Self::SeekTo(v) => v.is_finite() && v >= 0.0,
            Self::Volume(v) => (0.0..=crate::VOLUME_MAX).contains(&v),
            Self::Audio(id) | Self::Subtitle(Some(id)) => id > 0,
            Self::Speed(v) => SPEEDS.contains(&v),
            _ => true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteSkip {
    Intro,
    Recap,
    Credits,
    Preview,
    Undo,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RemoteTrack {
    pub id: i64,
    pub label: String,
}

/// Browser-visible state. File paths and media URLs are deliberately absent.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct RemoteState {
    pub title: String,
    pub media: bool,
    pub can_seek: bool,
    pub position: f64,
    pub duration: f64,
    pub paused: bool,
    pub volume: f64,
    pub muted: bool,
    pub volume_enabled: bool,
    pub volume_max: f64,
    pub speed: f64,
    pub speed_enabled: bool,
    pub fullscreen: bool,
    pub can_fullscreen: bool,
    pub previous: bool,
    pub next: bool,
    pub audio: Vec<RemoteTrack>,
    pub subtitles: Vec<RemoteTrack>,
    pub audio_id: Option<i64>,
    pub subtitle_id: Option<i64>,
    pub skip: Option<RemoteSkip>,
}

impl RemoteState {
    pub fn from_playback(playback: &PlaybackState) -> Self {
        Self {
            media: playback.path.is_some(),
            can_seek: playback.duration > 0.0,
            position: playback.position,
            duration: playback.duration,
            paused: playback.paused,
            volume: playback.volume,
            muted: playback.muted,
            volume_enabled: !playback.audio_passthrough,
            volume_max: crate::VOLUME_MAX,
            speed: playback.speed,
            audio_id: playback.audio_track,
            subtitle_id: playback.subtitle_track,
            ..Self::default()
        }
    }
}

/// Localized UI strings and theme values supplied by the host's generated catalogs.
pub struct RemotePage {
    pub language: String,
    pub strings: serde_json::Value,
    /// CSS custom properties generated from the host theme.
    pub theme: String,
}

#[derive(Default)]
struct View {
    state: RemoteState,
    revision: u64,
    media_revision: u64,
    thumbnail: Option<Thumbnail>,
    event: Arc<Vec<u8>>,
}

#[derive(Clone)]
struct Thumbnail {
    mime: &'static str,
    bytes: Arc<Vec<u8>>,
}

impl View {
    fn rebuild_event(&mut self) {
        #[derive(Serialize)]
        struct Payload<'a> {
            #[serde(flatten)]
            state: &'a RemoteState,
            /// The file the state describes: a phone names it in the commands it sends.
            file: u64,
            thumbnail: Option<u64>,
        }
        let payload = Payload {
            state: &self.state,
            file: self.media_revision,
            thumbnail: self.thumbnail.as_ref().map(|_| self.media_revision),
        };
        if let Ok(json) = serde_json::to_string(&payload) {
            self.event = Arc::new(format!("data: {json}\n\n").into_bytes());
            self.revision = self.revision.wrapping_add(1);
        }
    }
}

#[derive(Default)]
struct WrongCodes(BTreeMap<IpAddr, (Instant, u8)>);

impl WrongCodes {
    fn check(
        &mut self,
        peer: IpAddr,
        now: Instant,
        matches_code: impl FnOnce() -> bool,
    ) -> std::result::Result<(), u16> {
        self.0
            .retain(|_, (since, _)| now.duration_since(*since) < WRONG_WINDOW);
        let failures = self.0.get(&peer).map(|&(_, count)| count);
        if failures == Some(WRONG_LIMIT) {
            return Err(429);
        }
        if matches_code() {
            return Ok(());
        }
        if failures.is_none() && self.0.len() == MAX_WRONG_PEERS {
            // A full table drops its oldest entry rather than refusing every other address.
            let oldest = self
                .0
                .iter()
                .min_by_key(|(_, (since, _))| *since)
                .map(|(ip, _)| *ip);
            if let Some(ip) = oldest {
                self.0.remove(&ip);
            }
        }
        let (_, count) = self.0.entry(peer).or_insert((now, 0));
        *count += 1;
        Err(404)
    }
}

pub(super) struct Session {
    code: [u8; CODE_LEN],
    network: RemoteNetwork,
    pub cancel: Arc<AtomicBool>,
    view: Mutex<View>,
    changed: Condvar,
    /// Each command with the file the phone saw when it sent it (`None` from an older page).
    commands: Mutex<VecDeque<(RemoteCommand, Option<u64>)>>,
    wake: Box<dyn Fn() + Send + Sync>,
    clients: Mutex<BTreeMap<u64, IpAddr>>,
    clients_changed: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    wrong: Mutex<WrongCodes>,
    config: Vec<u8>,
    styles: String,
}

impl Session {
    pub(super) fn allows(&self, local: IpAddr, peer: IpAddr) -> bool {
        self.network.allows(local, peer)
    }

    fn authenticate<'a>(&self, path: &'a str, peer: IpAddr) -> std::result::Result<&'a str, u16> {
        let Some((code, resource)) = path
            .strip_prefix("/r/")
            .and_then(|path| path.split_once('/'))
        else {
            return Err(404);
        };
        lock(&self.wrong).check(peer, Instant::now(), || {
            let mut candidate = [0; CODE_LEN];
            let size = code.len().min(CODE_LEN);
            candidate[..size].copy_from_slice(&code.as_bytes()[..size]);
            bool::from(self.code.ct_eq(&candidate)) && size == code.len()
        })?;
        Ok(resource)
    }

    /// Tells the host that a phone connected or left. No lock is held while the callback runs.
    fn notify_clients(&self) {
        let callback = lock(&self.clients_changed).clone();
        if let Some(callback) = callback {
            callback();
        }
    }

    pub(super) fn close(&self) {
        let _view = lock(&self.view);
        self.cancel.store(true, Ordering::SeqCst);
        lock(&self.commands).clear();
        self.changed.notify_all();
    }

    fn enqueue(&self, command: RemoteCommand, file: Option<u64>) -> bool {
        let mut queue = lock(&self.commands);
        if self.cancel.load(Ordering::SeqCst) || queue.len() == MAX_COMMANDS {
            return false;
        }
        let wake = queue.is_empty();
        queue.push_back((command, file));
        drop(queue);
        if wake {
            (self.wake)();
        }
        true
    }
}

/// Owns the phone routes. Drop closes their event streams and invalidates the address.
pub struct RemoteControl {
    service: Arc<LanHttp>,
    session: Arc<Session>,
    port: u16,
}

impl RemoteControl {
    pub fn start(
        service: Arc<LanHttp>,
        network: RemoteNetwork,
        page: RemotePage,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self> {
        let mut entropy = [0u8; CODE_LEN / 2];
        getrandom::fill(&mut entropy).map_err(|e| CoreError::Io(e.to_string()))?;
        let mut code = String::with_capacity(CODE_LEN);
        for byte in entropy {
            let _ = write!(code, "{byte:02x}");
        }
        let mut view = View::default();
        view.rebuild_event();
        let session = Arc::new(Session {
            code: code
                .into_bytes()
                .try_into()
                .expect("fixed-width session code"),
            network,
            cancel: Arc::new(AtomicBool::new(false)),
            view: Mutex::new(view),
            changed: Condvar::new(),
            commands: Mutex::new(VecDeque::new()),
            wake: Box::new(wake),
            clients: Mutex::new(BTreeMap::new()),
            clients_changed: Mutex::new(None),
            wrong: Mutex::new(WrongCodes::default()),
            config: serde_json::to_vec(&serde_json::json!({
                "language": page.language, "strings": page.strings, "speeds": SPEEDS
            }))
            .map_err(|e| CoreError::Io(e.to_string()))?,
            styles: format!(":root{{{}}}\n{}", page.theme, page::CSS),
        });
        let port = service.attach_remote(Arc::clone(&session))?;
        Ok(Self {
            service,
            session,
            port,
        })
    }

    pub fn address(&self) -> String {
        format!(
            "http://{}:{}/r/{}/",
            self.session.network.address,
            self.port,
            self.code()
        )
    }

    pub fn code(&self) -> &str {
        std::str::from_utf8(&self.session.code).expect("ASCII session code")
    }

    pub fn clients(&self) -> Vec<IpAddr> {
        let mut peers: Vec<_> = lock(&self.session.clients).values().copied().collect();
        peers.sort_unstable();
        peers.dedup();
        peers
    }

    /// Calls `changed` whenever a phone connects or leaves, from the connection's thread, so a host
    /// needs no timer while nobody is connected.
    pub fn on_clients_changed(&self, changed: impl Fn() + Send + Sync + 'static) {
        *lock(&self.session.clients_changed) = Some(Arc::new(changed));
    }

    /// The commands phones sent since the last call, oldest first. A command from a page that
    /// named the file it showed is dropped when that is not the file published now, so a command
    /// made for file A never reaches file B.
    pub fn take_commands(&self) -> Vec<RemoteCommand> {
        let current = lock(&self.session.view).media_revision;
        lock(&self.session.commands)
            .drain(..)
            .filter(|(_, file)| file.is_none_or(|file| file == current))
            .map(|(command, _)| command)
            .collect()
    }

    pub fn publish(&self, state: RemoteState, media_revision: u64) {
        let mut view = lock(&self.session.view);
        if view.media_revision != media_revision {
            view.media_revision = media_revision;
            view.thumbnail = None;
        } else if view.state == state {
            return;
        }
        view.state = state;
        view.rebuild_event();
        self.session.changed.notify_all();
    }

    pub fn thumbnail_target(&self, media_revision: u64) -> RemoteThumbnail {
        RemoteThumbnail {
            session: Arc::downgrade(&self.session),
            media_revision,
        }
    }
}

/// Lets a host thumbnail worker publish one result without keeping the session open.
pub struct RemoteThumbnail {
    session: Weak<Session>,
    media_revision: u64,
}

impl RemoteThumbnail {
    pub fn is_current(&self) -> bool {
        self.session.upgrade().is_some_and(|session| {
            !session.cancel.load(Ordering::SeqCst)
                && lock(&session.view).media_revision == self.media_revision
        })
    }

    pub fn load(self, path: &Path) -> io::Result<()> {
        let Some(session) = self.session.upgrade() else {
            return Ok(());
        };
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_THUMBNAIL as u64 + 1)
            .read_to_end(&mut bytes)?;
        publish_thumbnail(&session, self.media_revision, bytes);
        Ok(())
    }
}

fn publish_thumbnail(session: &Session, media_revision: u64, bytes: Vec<u8>) {
    if bytes.len() > MAX_THUMBNAIL || session.cancel.load(Ordering::SeqCst) {
        return;
    }
    let mime = if bytes.starts_with(&[0xff, 0xd8]) {
        "image/jpeg"
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        "image/webp"
    } else {
        return;
    };
    let mut view = lock(&session.view);
    if view.media_revision == media_revision {
        view.thumbnail = Some(Thumbnail {
            mime,
            bytes: Arc::new(bytes),
        });
        view.rebuild_event();
        session.changed.notify_all();
    }
}

impl Drop for RemoteControl {
    fn drop(&mut self) {
        self.service.detach_remote(&self.session);
    }
}

pub(super) fn route(
    inner: &Arc<server::Inner>,
    conn: &server::Connection,
    stream: TcpStream,
    request: &request::Request,
) {
    page::route(inner, conn, stream, request);
}
