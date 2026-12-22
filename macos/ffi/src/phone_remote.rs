//! The phone remote control for the Mac app: the core's browser page, authentication and protocol
//! (`lanterna_core::cast::http::remote`) on the LAN listener the TV casting shares.
//!
//! Nothing here listens before [`PhoneRemote::start`]: the listener opens with the first session and
//! closes with the last one. Swift owns the playback side: it hands over what it knows of the player
//! ([`PhoneInput`]), which the core turns into the state the phones see and uses to judge each
//! [`PhoneCommand`] a phone sent; Swift runs the ones that pass through the same paths as the keyboard
//! and the bar.
//! The observer is told when commands are waiting and when a phone connected or left, so the app needs
//! no timer while nobody is connected. Observer calls come from the server's threads with no lock held.

use std::net::Ipv4Addr;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use lanterna_core as lc;
use lc::cast::http::LanHttp;
use lc::cast::http::remote::{
    FileWatch, RemoteCommand, RemoteControl, RemoteInput, RemoteNetwork, RemotePage, RemoteTrack,
    qr,
};
use lc::media::skip::SkipShown;

use crate::cast::devices::is_ethernet_name;
use crate::sync::lock_unpoisoned;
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

impl From<PhoneCommand> for RemoteCommand {
    fn from(c: PhoneCommand) -> Self {
        match c {
            PhoneCommand::PlayPause => Self::PlayPause,
            PhoneCommand::SeekRelative { secs } => Self::SeekRelative(secs),
            PhoneCommand::SeekTo { secs } => Self::SeekTo(secs),
            PhoneCommand::Volume { percent } => Self::Volume(percent),
            PhoneCommand::Mute => Self::Mute,
            PhoneCommand::Previous => Self::Previous,
            PhoneCommand::Next => Self::Next,
            PhoneCommand::CycleAudio => Self::CycleAudio,
            PhoneCommand::CycleSubtitle => Self::CycleSubtitle,
            PhoneCommand::Audio { id } => Self::Audio(id),
            PhoneCommand::Subtitle { id } => Self::Subtitle(id),
            PhoneCommand::Speed { value } => Self::Speed(value),
            PhoneCommand::Fullscreen => Self::Fullscreen,
            PhoneCommand::Skip => Self::Skip,
        }
    }
}

/// What the skip prompt of the window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PhoneSkipShown {
    Hidden,
    Offer { kind: ChapterKind },
    Undo { kind: ChapterKind },
}

impl From<PhoneSkipShown> for SkipShown {
    fn from(s: PhoneSkipShown) -> Self {
        match s {
            PhoneSkipShown::Hidden => Self::Hidden,
            PhoneSkipShown::Offer { kind } => Self::Offer(kind.into()),
            PhoneSkipShown::Undo { kind } => Self::Undo(kind.into()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PhoneTrack {
    pub id: i64,
    pub label: String,
}

/// What the app knows of the player. The core builds from it what the phone's page shows (never a
/// file path) and decides which commands may act. `playback` is the TV's while casting.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PhoneInput {
    pub title: String,
    /// A file is open.
    pub has_media: bool,
    /// The file is still loading.
    pub loading: bool,
    pub profile: MediaProfile,
    pub playback: PlaybackState,
    /// The window controls a TV.
    pub casting: bool,
    pub passthrough: bool,
    pub fullscreen: bool,
    pub can_previous: bool,
    pub can_next: bool,
    pub audio: Vec<PhoneTrack>,
    pub subtitles: Vec<PhoneTrack>,
    pub skip: PhoneSkipShown,
    /// A sheet waits for an answer on the window.
    pub dialog_open: bool,
}

impl From<PhoneInput> for RemoteInput {
    fn from(i: PhoneInput) -> Self {
        let tracks = |list: Vec<PhoneTrack>| -> Vec<RemoteTrack> {
            list.into_iter()
                .map(|t| RemoteTrack {
                    id: t.id,
                    label: t.label,
                })
                .collect()
        };
        let playback = i.playback;
        RemoteInput {
            title: i.title,
            has_media: i.has_media,
            loading: i.loading,
            profile: i.profile.into(),
            playback: lc::PlaybackState {
                position: playback.position,
                duration: playback.duration,
                paused: playback.paused,
                volume: playback.volume,
                muted: playback.muted,
                speed: playback.speed,
                audio_track: playback.audio_track,
                subtitle_track: playback.subtitle_track,
                ..lc::PlaybackState::default()
            },
            // The Mac's player state already is the TV's while casting.
            tv: None,
            casting: i.casting,
            passthrough: i.passthrough,
            fullscreen: i.fullscreen,
            can_previous: i.can_previous,
            can_next: i.can_next,
            audio: tracks(i.audio),
            subtitles: tracks(i.subtitles),
            skip: i.skip.into(),
            dialog_open: i.dialog_open,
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
    /// The file (by the app's load number) the phones were shown last.
    file: Mutex<FileWatch<i64>>,
}

#[uniffi::export]
impl PhoneRemote {
    #[uniffi::constructor]
    pub fn new(observer: Arc<dyn PhoneRemoteObserver>) -> Arc<PhoneRemote> {
        Arc::new(PhoneRemote {
            observer,
            control: Mutex::new(None),
            file: Mutex::new(FileWatch::default()),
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
        let network = RemoteNetwork::pick(if this_mac_only {
            Vec::new()
        } else {
            local_subnets()
        });
        let this_mac_only = network.is_this_computer_only();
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
        lock_unpoisoned(&self.file).forget();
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
        lock_unpoisoned(&self.file).forget();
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

    /// Sends the state to the phones (only when it changed). `load` names the file that is open (the
    /// app's own number for this load, `None` while none is): another one than the last call saw
    /// drops the thumbnail of the old one. Returns the revision the phones know the file by.
    pub fn publish(&self, input: PhoneInput, load: Option<i64>) -> u64 {
        let revision = {
            let mut file = lock_unpoisoned(&self.file);
            file.observe(load);
            file.revision()
        };
        if let Some(control) = self.current() {
            control.publish(RemoteInput::from(input).state(), revision);
        }
        revision
    }

    /// What the app may do for `command` now, or `None` to drop it: nothing while a file loads, for a
    /// file the phones did not see (`load` is the file that is open now), or behind a sheet except
    /// play, pause, seek, volume and mute; the others are held to what the file can do. A volume or
    /// seek comes back kept inside its range.
    pub fn allow(
        &self,
        command: PhoneCommand,
        input: PhoneInput,
        load: Option<i64>,
    ) -> Option<PhoneCommand> {
        let current = lock_unpoisoned(&self.file).is_current(load);
        RemoteInput::from(input)
            .allow(command.into(), current)
            .map(Into::into)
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
