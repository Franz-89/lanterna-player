//! The phone remote control for the Mac app: the core's browser page, authentication and protocol
//! (`lanterna_core::cast::http::remote`) on the LAN listener the TV casting shares.
//!
//! Nothing here listens before [`PhoneRemote::start`]: the listener opens with the first session and
//! closes with the last one. Swift owns the playback side: it publishes a [`PhoneState`], drains the
//! [`PhoneCommand`]s a phone sent and runs them through the same paths as the keyboard and the bar.
//! The observer is told when commands are waiting and when a phone connected or left, so the app needs
//! no timer while nobody is connected. Observer calls come from the server's threads with no lock held.

use std::net::Ipv4Addr;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use lanterna_core as lc;
use lc::cast::http::LanHttp;
use lc::cast::http::remote::{
    RemoteCommand, RemoteControl, RemoteNetwork, RemotePage, RemoteSkip, RemoteState, RemoteTrack,
    qr,
};

use crate::cast::devices::is_ethernet_name;
use crate::*;

/// The one LAN listener of the process, shared by the phone remote and TV casting. It binds nothing
/// until one of them asks.
pub(crate) fn lan() -> &'static Arc<LanHttp> {
    static LAN: OnceLock<Arc<LanHttp>> = OnceLock::new();
    LAN.get_or_init(|| Arc::new(LanHttp::default()))
}

/// Told by the server's threads; implemented in Swift, which hops to the main thread.
#[uniffi::export(with_foreign)]
pub trait PhoneRemoteObserver: Send + Sync {
    /// A phone queued a command (called each time the queue goes from empty to waiting).
    fn commands_ready(&self);
    /// A phone connected or left.
    fn clients_changed(&self);
}

/// A command a phone sent, already checked by the core (ranges, known speeds).
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Enum)]
pub enum PhoneCommand {
    PlayPause,
    SeekRelative {
        secs: f64,
    },
    SeekTo {
        secs: f64,
    },
    Volume {
        percent: f64,
    },
    Mute,
    Previous,
    Next,
    CycleAudio,
    CycleSubtitle,
    Audio {
        id: i64,
    },
    /// `None` turns the subtitles off.
    Subtitle {
        id: Option<i64>,
    },
    Speed {
        value: f64,
    },
    Fullscreen,
    Skip,
}

impl From<RemoteCommand> for PhoneCommand {
    fn from(c: RemoteCommand) -> Self {
        match c {
            RemoteCommand::PlayPause => Self::PlayPause,
            RemoteCommand::SeekRelative(secs) => Self::SeekRelative { secs },
            RemoteCommand::SeekTo(secs) => Self::SeekTo { secs },
            RemoteCommand::Volume(percent) => Self::Volume { percent },
            RemoteCommand::Mute => Self::Mute,
            RemoteCommand::Previous => Self::Previous,
            RemoteCommand::Next => Self::Next,
            RemoteCommand::CycleAudio => Self::CycleAudio,
            RemoteCommand::CycleSubtitle => Self::CycleSubtitle,
            RemoteCommand::Audio(id) => Self::Audio { id },
            RemoteCommand::Subtitle(id) => Self::Subtitle { id },
            RemoteCommand::Speed(value) => Self::Speed { value },
            RemoteCommand::Fullscreen => Self::Fullscreen,
            RemoteCommand::Skip => Self::Skip,
        }
    }
}

/// The skip button the phone shows: the chapter on offer, or the undo of an automatic skip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PhoneSkip {
    Intro,
    Recap,
    Credits,
    Preview,
    Undo,
}

impl From<PhoneSkip> for RemoteSkip {
    fn from(s: PhoneSkip) -> Self {
        match s {
            PhoneSkip::Intro => Self::Intro,
            PhoneSkip::Recap => Self::Recap,
            PhoneSkip::Credits => Self::Credits,
            PhoneSkip::Preview => Self::Preview,
            PhoneSkip::Undo => Self::Undo,
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PhoneTrack {
    pub id: i64,
    pub label: String,
}

/// What the phone's page shows. Never a file path.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PhoneState {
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
    pub audio: Vec<PhoneTrack>,
    pub subtitles: Vec<PhoneTrack>,
    pub audio_id: Option<i64>,
    pub subtitle_id: Option<i64>,
    pub skip: Option<PhoneSkip>,
}

impl From<PhoneState> for RemoteState {
    fn from(s: PhoneState) -> Self {
        let tracks = |list: Vec<PhoneTrack>| {
            list.into_iter()
                .map(|t| RemoteTrack {
                    id: t.id,
                    label: t.label,
                })
                .collect()
        };
        RemoteState {
            title: s.title,
            media: s.media,
            can_seek: s.can_seek,
            position: s.position,
            duration: s.duration,
            paused: s.paused,
            volume: s.volume,
            muted: s.muted,
            volume_enabled: s.volume_enabled,
            volume_max: s.volume_max,
            speed: s.speed,
            speed_enabled: s.speed_enabled,
            fullscreen: s.fullscreen,
            can_fullscreen: s.can_fullscreen,
            previous: s.previous,
            next: s.next,
            audio: tracks(s.audio),
            subtitles: tracks(s.subtitles),
            audio_id: s.audio_id,
            subtitle_id: s.subtitle_id,
            skip: s.skip.map(Into::into),
        }
    }
}

/// One localized word of the browser page (`name` is the page's own key).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PhoneWord {
    pub name: String,
    pub text: String,
}

/// The words and colours the page is built with, from the app's own catalog and theme.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PhonePage {
    pub language: String,
    pub words: Vec<PhoneWord>,
    /// CSS custom properties (`--name:value;`) generated from the app's theme.
    pub theme: String,
}

/// The QR code of the pairing link: `size` x `size` modules, row by row, true for a dark one. The quiet
/// zone is the drawer's.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PhoneQr {
    pub size: u32,
    pub modules: Vec<bool>,
}

/// A started session.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PhoneSession {
    /// The link a phone opens: `http://<ip>:<port>/r/<code>/`.
    pub address: String,
    pub code: String,
    pub qr: Option<PhoneQr>,
    /// No network card qualified: the link works from this Mac only.
    pub this_mac_only: bool,
}

/// The phone remote of one window. At most one session at a time.
#[derive(uniffi::Object)]
pub struct PhoneRemote {
    observer: Arc<dyn PhoneRemoteObserver>,
    control: Mutex<Option<Arc<RemoteControl>>>,
}

#[uniffi::export]
impl PhoneRemote {
    #[uniffi::constructor]
    pub fn new(observer: Arc<dyn PhoneRemoteObserver>) -> Arc<PhoneRemote> {
        Arc::new(PhoneRemote {
            observer,
            control: Mutex::new(None),
        })
    }

    /// Opens the listener if nothing else has, and starts a session with a new random code. Fails when a
    /// session is already running. `this_mac_only` serves this Mac's own browser alone (127.0.0.1), as when no
    /// network card qualifies; tests use it so they never depend on the network they run on.
    pub fn start(&self, page: PhonePage, this_mac_only: bool) -> Res<PhoneSession> {
        if self.current().is_some() {
            return Err(LanternaError::InvalidArgument {
                message: "the phone remote is already on".into(),
            });
        }
        let found = (!this_mac_only)
            .then(|| {
                local_subnets()
                    .into_iter()
                    .find_map(|(address, prefix)| RemoteNetwork::new(address, prefix))
            })
            .flatten();
        let (network, this_mac_only) = match found {
            Some(network) => (network, false),
            None => (
                RemoteNetwork::new(Ipv4Addr::LOCALHOST, 8).expect("loopback is allowed"),
                true,
            ),
        };
        let words = page
            .words
            .into_iter()
            .map(|w| (w.name, serde_json::Value::String(w.text)))
            .collect();
        let observer = Arc::clone(&self.observer);
        let control = RemoteControl::start(
            Arc::clone(lan()),
            network,
            RemotePage {
                language: page.language,
                strings: serde_json::Value::Object(words),
                theme: page.theme,
            },
            move || observer.commands_ready(),
        )?;
        let observer = Arc::clone(&self.observer);
        control.on_clients_changed(move || observer.clients_changed());
        let address = control.address();
        let session = PhoneSession {
            qr: qr::encode(&address).map(|m| PhoneQr {
                size: qr::SIZE as u32,
                modules: m.iter().flat_map(|row| row.iter().copied()).collect(),
            }),
            address,
            code: control.code().to_owned(),
            this_mac_only,
        };
        *self.control.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(control));
        Ok(session)
    }

    /// Ends the session: the link stops working, the phones are disconnected and the listener closes unless a
    /// TV is being cast to. Waits for the sockets, so call it off the main thread unless the app is quitting.
    pub fn stop(&self) {
        let control = self
            .control
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        drop(control);
    }

    pub fn is_on(&self) -> bool {
        self.current().is_some()
    }

    /// The addresses of the phones connected now, sorted, each once.
    pub fn clients(&self) -> Vec<String> {
        self.current()
            .map(|c| c.clients().iter().map(ToString::to_string).collect())
            .unwrap_or_default()
    }

    /// The commands phones sent since the last call, oldest first.
    pub fn take_commands(&self) -> Vec<PhoneCommand> {
        self.current()
            .map(|c| c.take_commands().into_iter().map(Into::into).collect())
            .unwrap_or_default()
    }

    /// Sends the state to the phones (only when it changed). `revision` names the loaded file: a new one
    /// drops the thumbnail of the old one.
    pub fn publish(&self, state: PhoneState, revision: u64) {
        if let Some(control) = self.current() {
            control.publish(state.into(), revision);
        }
    }

    /// Whether a thumbnail for `revision` is still wanted (the session is on and the file did not change).
    pub fn thumbnail_wanted(&self, revision: u64) -> bool {
        self.current()
            .is_some_and(|c| c.thumbnail_target(revision).is_current())
    }

    /// Hands the phones the picture of the file `revision` names (a JPEG, PNG or WebP of at most 512 KiB).
    /// Reads the file: call it off the main thread.
    pub fn publish_thumbnail(&self, revision: u64, path: String) -> bool {
        self.current().is_some_and(|c| {
            let target = c.thumbnail_target(revision);
            target.is_current() && target.load(Path::new(&path)).is_ok()
        })
    }
}

impl PhoneRemote {
    fn current(&self) -> Option<Arc<RemoteControl>> {
        self.control
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

/// `(address, prefix length)` of every private IPv4 address of an up Ethernet or Wi-Fi interface (the
/// same interfaces TV casting searches from), in the order the system lists them.
pub(crate) fn local_subnets() -> Vec<(Ipv4Addr, u8)> {
    let mut head: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: `head` is a valid out-pointer; the list it receives is freed below.
    if unsafe { libc::getifaddrs(&mut head) } != 0 {
        log::warn!("phone remote: cannot list the network interfaces");
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut at = head;
    while !at.is_null() {
        // SAFETY: `at` is a node of the list `getifaddrs` returned, valid until `freeifaddrs`.
        let entry = unsafe { &*at };
        at = entry.ifa_next;
        if entry.ifa_addr.is_null() || entry.ifa_netmask.is_null() {
            continue;
        }
        let flags = entry.ifa_flags as libc::c_int;
        if flags & libc::IFF_UP == 0 || flags & (libc::IFF_LOOPBACK | libc::IFF_POINTOPOINT) != 0 {
            continue;
        }
        // SAFETY: `ifa_name` is a NUL-terminated string of the node.
        let name = unsafe { std::ffi::CStr::from_ptr(entry.ifa_name) }.to_string_lossy();
        if !is_ethernet_name(&name) {
            continue;
        }
        // SAFETY: both pointers are not null; the family tells how to read the addresses.
        let (address, mask) = unsafe {
            if i32::from((*entry.ifa_addr).sa_family) != libc::AF_INET {
                continue;
            }
            (
                (*entry.ifa_addr.cast::<libc::sockaddr_in>())
                    .sin_addr
                    .s_addr,
                (*entry.ifa_netmask.cast::<libc::sockaddr_in>())
                    .sin_addr
                    .s_addr,
            )
        };
        let ip = Ipv4Addr::from(address.to_ne_bytes());
        let prefix = u32::from_be(mask).leading_ones() as u8;
        if ip.is_private() && !out.contains(&(ip, prefix)) {
            out.push((ip, prefix));
        }
    }
    // SAFETY: `head` came from `getifaddrs` and is not used after this.
    unsafe { libc::freeifaddrs(head) };
    out
}

#[cfg(test)]
mod tests;
