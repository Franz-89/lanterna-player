//! MPRIS: the standard way Linux desktops talk to media players. It puts Lanterna on the session
//! bus as `org.mpris.MediaPlayer2.lanterna`, so the keyboard's media keys and GNOME's media
//! controls can play, pause, skip and seek, and show the title, the position and a picture of the
//! video. Built on GIO's own D-Bus API (no extra crates), on the main thread.
//!
//! Mirrors the Windows media overlay and the Mac's Now Playing: the same commands, "next" and
//! "previous" enabled by the folder playlist, the title of the window, and a thumbnail at 10 % of the
//! duration made by the core's generator off the main thread.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk::prelude::*;
use gtk::{gio, glib};
use lanterna_core::{MediaInfo, MediaKind, ThumbnailGenerator, mpv::MpvLib};

use crate::cast::{self, MediaKey};
use crate::controller::{Controller, Update};
use crate::{startup, window};

const BUS_NAME: &str = "org.mpris.MediaPlayer2.lanterna";
const OBJECT_PATH: &str = "/org/mpris/MediaPlayer2";
const ROOT_IFACE: &str = "org.mpris.MediaPlayer2";
const PLAYER_IFACE: &str = "org.mpris.MediaPlayer2.Player";
const PROPS_IFACE: &str = "org.freedesktop.DBus.Properties";
const NO_TRACK: &str = "/org/mpris/MediaPlayer2/TrackList/NoTrack";
const APP_ID: &str = "io.github.franz_89.Lanterna";

/// Changes are sent at most this often (a volume drag or a state burst becomes one signal).
const FLUSH_AFTER: Duration = Duration::from_millis(80);
/// A position further than this from where the playback should be is a seek.
const SEEK_JUMP_SECS: f64 = 1.0;
/// Where the picture is taken, as a fraction of the duration (the Mac's choice).
const ART_FRACTION: f64 = 0.1;
/// Speeds the menu offers; the player's range as far as MPRIS is concerned.
const MIN_RATE: f64 = 0.5;
const MAX_RATE: f64 = 2.0;

const XML: &str = r#"
<node>
  <interface name="org.mpris.MediaPlayer2">
    <method name="Raise"/>
    <method name="Quit"/>
    <property name="CanQuit" type="b" access="read"/>
    <property name="CanRaise" type="b" access="read"/>
    <property name="HasTrackList" type="b" access="read"/>
    <property name="Identity" type="s" access="read"/>
    <property name="DesktopEntry" type="s" access="read"/>
    <property name="SupportedUriSchemes" type="as" access="read"/>
    <property name="SupportedMimeTypes" type="as" access="read"/>
  </interface>
  <interface name="org.mpris.MediaPlayer2.Player">
    <method name="Next"/>
    <method name="Previous"/>
    <method name="Pause"/>
    <method name="PlayPause"/>
    <method name="Stop"/>
    <method name="Play"/>
    <method name="Seek"><arg direction="in" name="Offset" type="x"/></method>
    <method name="SetPosition">
      <arg direction="in" name="TrackId" type="o"/>
      <arg direction="in" name="Position" type="x"/>
    </method>
    <method name="OpenUri"><arg direction="in" name="Uri" type="s"/></method>
    <signal name="Seeked"><arg name="Position" type="x"/></signal>
    <property name="PlaybackStatus" type="s" access="read"/>
    <property name="Rate" type="d" access="readwrite"/>
    <property name="Metadata" type="a{sv}" access="read"/>
    <property name="Volume" type="d" access="readwrite"/>
    <property name="Position" type="x" access="read"/>
    <property name="MinimumRate" type="d" access="read"/>
    <property name="MaximumRate" type="d" access="read"/>
    <property name="CanGoNext" type="b" access="read"/>
    <property name="CanGoPrevious" type="b" access="read"/>
    <property name="CanPlay" type="b" access="read"/>
    <property name="CanPause" type="b" access="read"/>
    <property name="CanSeek" type="b" access="read"/>
    <property name="CanControl" type="b" access="read"/>
  </interface>
</node>"#;

// ---------------------------------------------------------------------------------------------
// Pure parts

/// Seconds to the microseconds MPRIS uses (negative and non-finite values become 0).
pub fn to_micros(secs: f64) -> i64 {
    if secs.is_finite() && secs > 0.0 {
        (secs * 1_000_000.0).round().min(i64::MAX as f64) as i64
    } else {
        0
    }
}

pub fn from_micros(us: i64) -> f64 {
    us as f64 / 1_000_000.0
}

/// The object path naming the `n`th file of this run.
pub fn track_id(n: u64) -> String {
    format!("/io/github/franz_89/Lanterna/track/{n}")
}

/// `(can_go_previous, can_go_next)` for the file's place in its folder playlist.
pub fn can_go(folder: Option<(usize, usize)>) -> (bool, bool) {
    (
        folder.is_some_and(|(i, _)| i > 0),
        folder.is_some_and(|(i, n)| i + 1 < n),
    )
}

/// Where the picture is taken, in seconds; `None` when the duration is unknown.
pub fn art_seconds(duration: f64) -> Option<f64> {
    (duration.is_finite() && duration > 0.0).then_some(duration * ART_FRACTION)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Stopped,
    Playing,
    Paused,
}

impl Status {
    /// Windows' rule: stopped without a file, paused at the end of one.
    pub fn of(has_media: bool, paused: bool, eof: bool) -> Status {
        if !has_media {
            Status::Stopped
        } else if paused || eof {
            Status::Paused
        } else {
            Status::Playing
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Status::Stopped => "Stopped",
            Status::Playing => "Playing",
            Status::Paused => "Paused",
        }
    }
}

/// The file the controls describe.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackMeta {
    pub id: String,
    pub title: String,
    pub url: String,
    pub length_us: i64,
    pub art_url: Option<String>,
    /// Artist and album of a music file (from its tags).
    pub artist: Option<String>,
    pub album: Option<String>,
}

/// The `Metadata` dictionary (`NoTrack` and nothing else when there is no file).
pub fn metadata(track: Option<&TrackMeta>) -> HashMap<String, glib::Variant> {
    let mut map = HashMap::new();
    let id = track.map_or(NO_TRACK, |t| t.id.as_str());
    if let Ok(path) = glib::variant::ObjectPath::try_from(id.to_owned()) {
        map.insert("mpris:trackid".to_owned(), path.to_variant());
    }
    if let Some(t) = track {
        if t.length_us > 0 {
            map.insert("mpris:length".to_owned(), t.length_us.to_variant());
        }
        map.insert("xesam:title".to_owned(), t.title.to_variant());
        // An empty list when there is no artist: GNOME shows "Unknown artist" when the key is missing.
        let artists: Vec<&str> = t.artist.as_deref().into_iter().collect();
        map.insert("xesam:artist".to_owned(), artists.to_variant());
        if let Some(album) = &t.album {
            map.insert("xesam:album".to_owned(), album.to_variant());
        }
        map.insert("xesam:url".to_owned(), t.url.to_variant());
        if let Some(art) = &t.art_url {
            map.insert("mpris:artUrl".to_owned(), art.to_variant());
        }
    }
    map
}

/// What a client can see change; two equal snapshots need no signal. The file itself is a counter
/// (`track_rev`) so building one never copies strings.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Snapshot {
    pub status: Status,
    pub track_rev: u64,
    pub has_media: bool,
    /// Volume in hundredths (app volume 0-130 is MPRIS 0.0-1.3).
    pub volume: i32,
    /// Speed in thousandths.
    pub rate: i32,
    pub can_previous: bool,
    pub can_next: bool,
}

/// The properties that differ between two snapshots.
pub fn changed(old: &Snapshot, new: &Snapshot) -> Vec<&'static str> {
    let mut names = Vec::new();
    let mut add = |differs: bool, name: &'static str| {
        if differs {
            names.push(name);
        }
    };
    add(old.status != new.status, "PlaybackStatus");
    add(old.track_rev != new.track_rev, "Metadata");
    add(old.volume != new.volume, "Volume");
    add(old.rate != new.rate, "Rate");
    add(old.can_next != new.can_next, "CanGoNext");
    add(old.can_previous != new.can_previous, "CanGoPrevious");
    if old.has_media != new.has_media {
        names.extend(["CanPlay", "CanPause", "CanSeek"]);
    }
    names
}

/// True when `position` is not where playback that was at `last_position` (`elapsed` seconds ago,
/// running or not) should be: the user, or a client, sought. A position that lags behind (a stall
/// while buffering or loading) is not a seek unless it went back.
pub fn is_seek(last_position: f64, playing: bool, speed: f64, elapsed: f64, position: f64) -> bool {
    let expected = if playing {
        last_position + elapsed * speed
    } else {
        last_position
    };
    position > expected + SEEK_JUMP_SECS || position < last_position - SEEK_JUMP_SECS
}

/// The MIME types of the desktop file, which is also what the file manager offers for "Open with".
fn mime_types() -> Vec<String> {
    include_str!("../data/io.github.franz_89.Lanterna.desktop")
        .lines()
        .find_map(|l| l.strip_prefix("MimeType="))
        .map(|v| {
            v.split(';')
                .filter(|m| !m.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn cache_dir() -> PathBuf {
    glib::user_cache_dir().join("Lanterna").join("mpris")
}

/// Makes the picture with a short-lived generator (as the Mac does), so no extra player stays
/// around. Runs on a worker thread.
fn make_art(
    libmpv: &Path,
    dir: &Path,
    file: &Path,
    secs: f64,
    token: u64,
) -> Result<PathBuf, String> {
    let lib = MpvLib::load(libmpv).map_err(|e| e.to_string())?;
    let generator = ThumbnailGenerator::new(lib, dir).map_err(|e| e.to_string())?;
    let out = generator
        .thumbnail_at(file, secs)
        .map_err(|e| e.to_string());
    generator.shutdown();
    claim(dir, &out?, token)
}

/// Makes a picture the generator cached in `cache` this request's own: renamed to a name no other
/// request uses, so a late worker for the same file can never delete the one now announced. A
/// picture outside the cache (a cover image beside the music) is the user's file: returned as it is.
fn claim(cache: &Path, picture: &Path, token: u64) -> Result<PathBuf, String> {
    let (Ok(root), Ok(real)) = (cache.canonicalize(), picture.canonicalize()) else {
        return Ok(picture.to_path_buf());
    };
    if !real.starts_with(&root) {
        return Ok(picture.to_path_buf());
    }
    let own = real.with_file_name(format!("art-{}-{token}.jpg", std::process::id()));
    std::fs::rename(&real, &own).map_err(|e| e.to_string())?;
    Ok(own)
}

/// Finds the cover of a music file (embedded, or an image beside it) with a short-lived generator.
/// An embedded cover is written into `dir`; a folder image is named where it is. Runs on a worker
/// thread. `None` when the file has no cover.
fn make_cover(
    libmpv: &Path,
    dir: &Path,
    file: &Path,
    token: u64,
) -> Result<Option<PathBuf>, String> {
    let lib = MpvLib::load(libmpv).map_err(|e| e.to_string())?;
    let generator = ThumbnailGenerator::new(lib, dir).map_err(|e| e.to_string())?;
    let out = generator.cover_art(file).map_err(|e| e.to_string());
    generator.shutdown();
    out?.map(|picture| claim(dir, &picture, token)).transpose()
}

/// Removes every picture (dot-folders are a generator's work area while it runs).
fn clean_cache() {
    let Ok(entries) = std::fs::read_dir(cache_dir()) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry.file_name().to_string_lossy().starts_with('.') {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Deletes one picture this service made, unless it is `keep`. Only a plain file that really lies
/// inside the cache (symbolic links and `..` resolved) is ever removed; a cover image beside the
/// music, or any folder, is never touched. The picture's folder goes too once it is empty.
fn remove_art(picture: &Path, keep: Option<&Path>) {
    remove_art_in(&cache_dir(), picture, keep);
}

fn remove_art_in(cache: &Path, picture: &Path, keep: Option<&Path>) {
    if keep == Some(picture) {
        return;
    }
    let (Ok(root), Ok(real)) = (cache.canonicalize(), picture.canonicalize()) else {
        return;
    };
    if real == root || !real.starts_with(&root) || !real.is_file() {
        return;
    }
    let _ = std::fs::remove_file(&real);
    if let Some(dir) = real.parent().filter(|d| *d != root) {
        // Fails (and keeps it) when anything else is still in there.
        let _ = std::fs::remove_dir(dir);
    }
}

// ---------------------------------------------------------------------------------------------
// The service

struct Timeline {
    at: Instant,
    position: f64,
    playing: bool,
    speed: f64,
}

struct Inner {
    controller: Rc<Controller>,
    window: gtk::Window,
    connection: RefCell<Option<gio::DBusConnection>>,
    registrations: RefCell<Vec<gio::RegistrationId>>,
    owner: RefCell<Option<gio::OwnerId>>,
    mimes: Vec<String>,
    track: RefCell<Option<TrackMeta>>,
    track_rev: Cell<u64>,
    next_track: Cell<u64>,
    art_gen: Cell<u64>,
    /// The picture of the current file (the one `Metadata` should name).
    art_file: RefCell<Option<PathBuf>>,
    /// The picture the last `Metadata` signal named; its folder is deleted once a signal has moved on.
    announced_art: RefCell<Option<PathBuf>>,
    /// A file is being opened: Play and Pause already apply to it.
    opening: Cell<bool>,
    /// Path of the current file, to tell its position from the previous file's.
    track_path: RefCell<Option<String>>,
    sent: Cell<Option<Snapshot>>,
    flush: RefCell<Option<glib::SourceId>>,
    timeline: RefCell<Option<Timeline>>,
    closed: Cell<bool>,
}

pub struct Mpris {
    inner: Rc<Inner>,
}

impl Mpris {
    /// Takes the bus name and publishes the two interfaces; the player is shown to clients as soon
    /// as the name is owned. Call it once the first frame is on screen.
    pub fn start(controller: &Rc<Controller>, window: &gtk::Window) -> Mpris {
        let inner = Rc::new(Inner {
            controller: controller.clone(),
            window: window.clone(),
            connection: RefCell::new(None),
            registrations: RefCell::new(Vec::new()),
            owner: RefCell::new(None),
            mimes: mime_types(),
            track: RefCell::new(None),
            track_rev: Cell::new(0),
            next_track: Cell::new(1),
            art_gen: Cell::new(0),
            art_file: RefCell::new(None),
            announced_art: RefCell::new(None),
            opening: Cell::new(false),
            track_path: RefCell::new(None),
            sent: Cell::new(None),
            flush: RefCell::new(None),
            timeline: RefCell::new(None),
            closed: Cell::new(false),
        });
        // Pictures left by a run that did not end cleanly.
        clean_cache();
        if let Some(info) = controller.media() {
            inner.on_loaded(&info);
        }
        inner.sent.set(Some(inner.snapshot()));
        let weak = Rc::downgrade(&inner);
        controller.subscribe(move |_, update| {
            if let Some(inner) = weak.upgrade() {
                inner.on_update(update);
            }
        });
        let owner = gio::bus_own_name(
            gio::BusType::Session,
            BUS_NAME,
            gio::BusNameOwnerFlags::DO_NOT_QUEUE,
            {
                let weak = Rc::downgrade(&inner);
                move |connection, _| {
                    if let Some(inner) = weak.upgrade() {
                        inner.register(&connection);
                    }
                }
            },
            |_, _| {},
            |_, name| eprintln!("lanterna: media controls unavailable (cannot own {name})"),
        );
        *inner.owner.borrow_mut() = Some(owner);
        Mpris { inner }
    }

    /// Gives the name and the objects back and removes the picture.
    pub fn shutdown(&self) {
        let inner = &self.inner;
        inner.closed.set(true);
        if let Some(source) = inner.flush.borrow_mut().take() {
            source.remove();
        }
        inner.art_gen.set(inner.art_gen.get() + 1);
        if let Some(connection) = inner.connection.borrow_mut().take() {
            for id in inner.registrations.borrow_mut().drain(..) {
                let _ = connection.unregister_object(id);
            }
        }
        if let Some(owner) = inner.owner.borrow_mut().take() {
            gio::bus_unown_name(owner);
        }
        clean_cache();
    }
}

impl Inner {
    fn register(self: &Rc<Self>, connection: &gio::DBusConnection) {
        let Ok(node) = gio::DBusNodeInfo::for_xml(XML) else {
            eprintln!("lanterna: media controls: bad interface description");
            return;
        };
        for name in [ROOT_IFACE, PLAYER_IFACE] {
            let Some(info) = node.lookup_interface(name) else {
                continue;
            };
            let (calls, gets, sets) = (
                Rc::downgrade(self),
                Rc::downgrade(self),
                Rc::downgrade(self),
            );
            let built = connection
                .register_object(OBJECT_PATH, &info)
                .method_call(move |_, _, _, iface, method, params, invocation| {
                    match calls.upgrade() {
                        Some(inner) => inner.call(iface.unwrap_or(""), method, &params, invocation),
                        None => invocation.return_value(None),
                    }
                })
                .property(move |_, _, _, iface, prop| {
                    gets.upgrade()
                        .and_then(|inner| inner.property(iface, prop))
                        .unwrap_or_else(|| false.to_variant())
                })
                .set_property(move |_, _, _, iface, prop, value| {
                    sets.upgrade()
                        .is_some_and(|inner| inner.set_property(iface, prop, &value))
                })
                .build();
            match built {
                Ok(id) => self.registrations.borrow_mut().push(id),
                Err(e) => eprintln!("lanterna: media controls: cannot register {name}: {e}"),
            }
        }
        *self.connection.borrow_mut() = Some(connection.clone());
    }

    // ---- state

    fn has_media(&self) -> bool {
        self.track.borrow().is_some()
    }

    fn snapshot(&self) -> Snapshot {
        let st = self.controller.state();
        let has_media = self.has_media();
        let folder = self.controller.player().and_then(|p| p.folder_position());
        let (can_previous, can_next) = if has_media {
            can_go(folder)
        } else {
            (false, false)
        };
        Snapshot {
            status: Status::of(has_media, st.paused, st.eof_reached),
            track_rev: self.track_rev.get(),
            has_media,
            volume: st.volume.round() as i32,
            rate: (st.speed * 1000.0).round() as i32,
            can_previous,
            can_next,
        }
    }

    fn touch_track(&self) {
        self.track_rev.set(self.track_rev.get() + 1);
    }

    fn on_update(self: &Rc<Self>, update: &Update) {
        if self.closed.get() {
            return;
        }
        match update {
            Update::Opening => {
                *self.track.borrow_mut() = None;
                *self.track_path.borrow_mut() = None;
                *self.art_file.borrow_mut() = None;
                self.opening.set(true);
                self.touch_track();
                self.art_gen.set(self.art_gen.get() + 1);
                *self.timeline.borrow_mut() = None;
                self.schedule_flush();
            }
            Update::Loaded(info) => {
                self.on_loaded(info);
                self.schedule_flush();
            }
            Update::Error(_) | Update::Failed(_) => self.opening.set(false),
            Update::State | Update::Ended(_) => {
                self.watch_seek();
                if self.snapshot() != self.sent.get().unwrap_or_else(|| self.snapshot()) {
                    self.schedule_flush();
                }
            }
            _ => {}
        }
    }

    fn on_loaded(self: &Rc<Self>, info: &MediaInfo) {
        let n = self.next_track.get();
        self.next_track.set(n + 1);
        let path = PathBuf::from(&info.path);
        *self.track.borrow_mut() = Some(TrackMeta {
            id: track_id(n),
            title: window::media_title(info),
            url: gio::File::for_path(&path).uri().to_string(),
            length_us: to_micros(info.duration),
            art_url: None,
            artist: info
                .artist
                .clone()
                .map(|a| a.trim().to_owned())
                .filter(|a| !a.is_empty()),
            album: info
                .album
                .clone()
                .map(|a| a.trim().to_owned())
                .filter(|a| !a.is_empty()),
        });
        *self.track_path.borrow_mut() = Some(info.path.clone());
        *self.art_file.borrow_mut() = None;
        self.opening.set(false);
        self.touch_track();
        *self.timeline.borrow_mut() = None;
        self.request_art(info);
    }

    /// Sends `Seeked` when the position is not where playback should have brought it.
    fn watch_seek(&self) {
        if !self.has_media() {
            return;
        }
        let st = self.controller.state();
        // A state that still describes the previous file must not seed the timeline: the jump to
        // the new file's position would look like a seek.
        if st.path != *self.track_path.borrow() {
            return;
        }
        let playing = !st.paused && !st.eof_reached;
        let now = Instant::now();
        let seeked = self.timeline.borrow().as_ref().is_some_and(|t| {
            is_seek(
                t.position,
                t.playing,
                t.speed,
                now.duration_since(t.at).as_secs_f64(),
                st.position,
            )
        });
        *self.timeline.borrow_mut() = Some(Timeline {
            at: now,
            position: st.position,
            playing,
            speed: st.speed,
        });
        if seeked {
            self.emit(
                PLAYER_IFACE,
                "Seeked",
                &(to_micros(st.position),).to_variant(),
            );
        }
    }

    // ---- signals

    fn schedule_flush(self: &Rc<Self>) {
        if self.flush.borrow().is_some() {
            return;
        }
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(FLUSH_AFTER, move || {
            if let Some(inner) = weak.upgrade() {
                inner.flush.borrow_mut().take();
                inner.flush_changes();
            }
        });
        *self.flush.borrow_mut() = Some(id);
    }

    fn flush_changes(&self) {
        if self.closed.get() {
            return;
        }
        self.send_changes();
        self.sweep_art();
    }

    /// Deletes the picture the previous `Metadata` named, now that a signal has moved on from it.
    fn sweep_art(&self) {
        let current = self.art_file.borrow().clone();
        let old = {
            let mut announced = self.announced_art.borrow_mut();
            if *announced == current {
                return;
            }
            std::mem::replace(&mut *announced, current.clone())
        };
        if let Some(old) = old {
            remove_art(&old, current.as_deref());
        }
    }

    fn send_changes(&self) {
        let now = self.snapshot();
        let Some(old) = self.sent.replace(Some(now)) else {
            return;
        };
        let names = changed(&old, &now);
        if names.is_empty() {
            return;
        }
        let mut dict: HashMap<String, glib::Variant> = HashMap::new();
        for name in names {
            if let Some(value) = self.property(PLAYER_IFACE, name) {
                dict.insert(name.to_owned(), value);
            }
        }
        let invalidated: Vec<String> = Vec::new();
        self.emit(
            PROPS_IFACE,
            "PropertiesChanged",
            &(PLAYER_IFACE, dict, invalidated).to_variant(),
        );
    }

    fn emit(&self, iface: &str, signal: &str, parameters: &glib::Variant) {
        if let Some(connection) = self.connection.borrow().as_ref() {
            let _ = connection.emit_signal(None, OBJECT_PATH, iface, signal, Some(parameters));
        }
    }

    // ---- properties

    fn property(&self, iface: &str, name: &str) -> Option<glib::Variant> {
        let st = self.controller.state();
        let has_media = self.has_media();
        let value = match (iface, name) {
            (ROOT_IFACE, "CanQuit" | "CanRaise") => true.to_variant(),
            (ROOT_IFACE, "HasTrackList") => false.to_variant(),
            (ROOT_IFACE, "Identity") => window::APP_TITLE.to_variant(),
            (ROOT_IFACE, "DesktopEntry") => APP_ID.to_variant(),
            (ROOT_IFACE, "SupportedUriSchemes") => vec!["file".to_owned()].to_variant(),
            (ROOT_IFACE, "SupportedMimeTypes") => self.mimes.to_variant(),
            (PLAYER_IFACE, "PlaybackStatus") => Status::of(has_media, st.paused, st.eof_reached)
                .as_str()
                .to_variant(),
            (PLAYER_IFACE, "Rate") => st.speed.to_variant(),
            (PLAYER_IFACE, "Metadata") => metadata(self.track.borrow().as_ref()).to_variant(),
            (PLAYER_IFACE, "Volume") => (st.volume / 100.0).to_variant(),
            (PLAYER_IFACE, "Position") => {
                to_micros(if has_media { st.position } else { 0.0 }).to_variant()
            }
            (PLAYER_IFACE, "MinimumRate") => MIN_RATE.to_variant(),
            (PLAYER_IFACE, "MaximumRate") => MAX_RATE.to_variant(),
            (PLAYER_IFACE, "CanGoNext" | "CanGoPrevious") => {
                let folder = self.controller.player().and_then(|p| p.folder_position());
                let (previous, next) = if has_media {
                    can_go(folder)
                } else {
                    (false, false)
                };
                (if name == "CanGoNext" { next } else { previous }).to_variant()
            }
            (PLAYER_IFACE, "CanPlay" | "CanPause" | "CanSeek") => has_media.to_variant(),
            (PLAYER_IFACE, "CanControl") => true.to_variant(),
            _ => return None,
        };
        Some(value)
    }

    fn set_property(&self, iface: &str, name: &str, value: &glib::Variant) -> bool {
        match (iface, name, value.get::<f64>()) {
            (PLAYER_IFACE, "Volume", Some(v)) if v.is_finite() => {
                // Same path as the volume slider: clamped, remembered and saved like it.
                self.controller.set_volume(v * 100.0);
                true
            }
            (PLAYER_IFACE, "Rate", Some(v)) if v.is_finite() => {
                self.controller.set_speed(v.clamp(MIN_RATE, MAX_RATE));
                true
            }
            _ => false,
        }
    }

    // ---- methods

    fn call(
        &self,
        iface: &str,
        method: &str,
        params: &glib::Variant,
        invocation: gio::DBusMethodInvocation,
    ) {
        let controller = &self.controller;
        let has_media = self.has_media();
        // Between the request for a file and its load, Play and Pause apply to the file being opened.
        let can_toggle = has_media || self.opening.get();
        // While casting, the TV is the player: the keys go there.
        let key = match (iface, method) {
            (PLAYER_IFACE, "Play") => Some(MediaKey::Play),
            (PLAYER_IFACE, "Pause") => Some(MediaKey::Pause),
            (PLAYER_IFACE, "PlayPause") => Some(MediaKey::PlayPause),
            (PLAYER_IFACE, "Stop") => Some(MediaKey::Stop),
            (PLAYER_IFACE, "Next") => Some(MediaKey::Next),
            (PLAYER_IFACE, "Previous") => Some(MediaKey::Previous),
            (PLAYER_IFACE, "Seek") => params
                .get::<(i64,)>()
                .map(|(offset,)| MediaKey::SeekBy(from_micros(offset))),
            (PLAYER_IFACE, "SetPosition") => params
                .get::<(glib::variant::ObjectPath, i64)>()
                .map(|(_, position)| MediaKey::SeekTo(from_micros(position))),
            _ => None,
        };
        if let Some(key) = key
            && has_media
            && cast::route_media_key(key)
        {
            invocation.return_value(None);
            return;
        }
        match (iface, method) {
            (ROOT_IFACE, "Raise") => self.window.present(),
            (ROOT_IFACE, "Quit") => self.window.close(),
            (PLAYER_IFACE, "Play") if can_toggle => controller.set_paused(false),
            (PLAYER_IFACE, "Pause") if can_toggle => controller.set_paused(true),
            // Windows' meaning of Stop: the file stays open, paused where it is.
            (PLAYER_IFACE, "Stop") if can_toggle => controller.set_paused(true),
            (PLAYER_IFACE, "PlayPause") if can_toggle => controller.toggle_pause(),
            (PLAYER_IFACE, "Next") => controller.next_in_folder(),
            (PLAYER_IFACE, "Previous") => controller.previous_in_folder(),
            (PLAYER_IFACE, "Seek") if has_media => {
                if let Some((offset,)) = params.get::<(i64,)>() {
                    controller.seek_relative(from_micros(offset));
                }
            }
            (PLAYER_IFACE, "SetPosition") if has_media => {
                if let Some((id, position)) = params.get::<(glib::variant::ObjectPath, i64)>() {
                    let current = self
                        .track
                        .borrow()
                        .as_ref()
                        .map(|t| (t.id.clone(), t.length_us));
                    // A stale track id (the file changed since the client looked) is ignored.
                    if let Some((current, length)) = current
                        && id.as_str() == current
                        && position >= 0
                        // A length of 0 means the duration is not known yet: no upper bound.
                        && (length == 0 || position <= length)
                    {
                        controller.seek_exact(from_micros(position));
                    }
                }
            }
            (PLAYER_IFACE, "OpenUri") => {
                if let Some((uri,)) = params.get::<(String,)>() {
                    let file = gio::File::for_uri(&uri);
                    if file.uri_scheme().as_deref() == Some("file")
                        && let Some(path) = file.path()
                    {
                        controller.open(path);
                    }
                }
            }
            _ => {}
        }
        invocation.return_value(None);
    }

    // ---- artwork

    fn request_art(self: &Rc<Self>, info: &MediaInfo) {
        let generation = self.art_gen.get() + 1;
        self.art_gen.set(generation);
        if info.kind == MediaKind::Audio {
            self.request_cover(generation, info);
            return;
        }
        let Some(secs) = art_seconds(info.duration).filter(|_| info.video_width > 0) else {
            return;
        };
        let (libmpv, dir, file) = (
            startup::libmpv_path(),
            cache_dir(),
            PathBuf::from(&info.path),
        );
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let made =
                gio::spawn_blocking(move || make_art(&libmpv, &dir, &file, secs, generation)).await;
            let Some(inner) = weak.upgrade() else { return };
            match made {
                Ok(Ok(picture)) => inner.art_ready(generation, picture),
                Ok(Err(e)) => eprintln!("lanterna: media controls: no picture: {e}"),
                Err(_) => {}
            }
        });
    }

    /// The cover of a music file is the picture the media controls show.
    fn request_cover(self: &Rc<Self>, generation: u64, info: &MediaInfo) {
        let (libmpv, dir, file) = (
            startup::libmpv_path(),
            cache_dir(),
            PathBuf::from(&info.path),
        );
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let made =
                gio::spawn_blocking(move || make_cover(&libmpv, &dir, &file, generation)).await;
            let Some(inner) = weak.upgrade() else { return };
            match made {
                Ok(Ok(Some(picture))) => inner.art_ready(generation, picture),
                // No cover: the controls show their own placeholder.
                Ok(Ok(None)) | Err(_) => {}
                Ok(Err(e)) => eprintln!("lanterna: media controls: no cover: {e}"),
            }
        });
    }

    /// Deletes a picture nobody will use, unless it is the one the controls show or announced.
    fn drop_stale_art(&self, picture: &Path) {
        let announced = self.announced_art.borrow().clone();
        let current = self.art_file.borrow().clone();
        // Every request has its own file, so only the very file in use must stay.
        if [announced, current]
            .iter()
            .flatten()
            .any(|keep| keep == picture)
        {
            return;
        }
        remove_art(picture, None);
    }

    fn art_ready(self: &Rc<Self>, generation: u64, picture: PathBuf) {
        if self.closed.get() || generation != self.art_gen.get() {
            // Superseded (or too late): nothing will announce this picture.
            self.drop_stale_art(&picture);
            return;
        }
        let url = gio::File::for_path(&picture).uri().to_string();
        if let Some(track) = self.track.borrow_mut().as_mut() {
            track.art_url = Some(url);
        } else {
            self.drop_stale_art(&picture);
            return;
        }
        self.touch_track();
        *self.art_file.borrow_mut() = Some(picture);
        self.schedule_flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track() -> TrackMeta {
        TrackMeta {
            id: track_id(3),
            title: "clip.mkv".into(),
            url: "file:///tmp/clip.mkv".into(),
            length_us: 90_500_000,
            art_url: Some("file:///tmp/a.jpg".into()),
            artist: None,
            album: None,
        }
    }

    #[test]
    fn micros_round_trip_and_clamp() {
        assert_eq!(to_micros(1.5), 1_500_000);
        assert_eq!(to_micros(-4.0), 0);
        assert_eq!(to_micros(f64::NAN), 0);
        assert_eq!(to_micros(f64::INFINITY), 0);
        assert!((from_micros(2_250_000) - 2.25).abs() < 1e-9);
    }

    #[test]
    fn track_ids_are_valid_object_paths_and_differ() {
        for n in [1, 2, 99] {
            assert!(glib::variant::ObjectPath::try_from(track_id(n)).is_ok());
        }
        assert_ne!(track_id(1), track_id(2));
    }

    #[test]
    fn next_and_previous_follow_the_folder_playlist() {
        assert_eq!(can_go(None), (false, false));
        assert_eq!(can_go(Some((0, 1))), (false, false));
        assert_eq!(can_go(Some((0, 3))), (false, true));
        assert_eq!(can_go(Some((1, 3))), (true, true));
        assert_eq!(can_go(Some((2, 3))), (true, false));
    }

    #[test]
    fn picture_is_taken_at_ten_percent() {
        assert_eq!(art_seconds(200.0), Some(20.0));
        assert_eq!(art_seconds(0.0), None);
        assert_eq!(art_seconds(f64::NAN), None);
    }

    #[test]
    fn status_follows_windows() {
        assert_eq!(Status::of(false, false, false), Status::Stopped);
        assert_eq!(Status::of(true, false, false), Status::Playing);
        assert_eq!(Status::of(true, true, false), Status::Paused);
        assert_eq!(Status::of(true, false, true), Status::Paused);
    }

    #[test]
    fn metadata_has_the_standard_keys() {
        let m = metadata(Some(&track()));
        for key in [
            "mpris:trackid",
            "mpris:length",
            "xesam:title",
            "xesam:artist",
            "xesam:url",
            "mpris:artUrl",
        ] {
            assert!(m.contains_key(key), "{key}");
        }
        assert_eq!(m["mpris:length"].get::<i64>(), Some(90_500_000));
        assert_eq!(
            m["xesam:title"].get::<String>().as_deref(),
            Some("clip.mkv")
        );
        assert_eq!(m["mpris:trackid"].type_().as_str(), "o");
    }

    #[test]
    fn a_song_names_its_artist_and_album() {
        let mut t = track();
        // A video names no artist: an empty list, and no album key.
        let video = metadata(Some(&t));
        assert_eq!(video["xesam:artist"].get::<Vec<String>>(), Some(vec![]));
        assert!(!video.contains_key("xesam:album"));
        t.artist = Some("Ada".into());
        t.album = Some("First".into());
        let song = metadata(Some(&t));
        assert_eq!(
            song["xesam:artist"].get::<Vec<String>>(),
            Some(vec!["Ada".to_owned()])
        );
        assert_eq!(
            song["xesam:album"].get::<String>().as_deref(),
            Some("First")
        );
    }

    #[test]
    fn cleanup_removes_only_files_made_in_the_cache() {
        let base = std::env::temp_dir().join(format!("lanterna-mpris-{}", std::process::id()));
        let cache = base.join("cache");
        let music = base.join("music");
        std::fs::create_dir_all(cache.join("key")).unwrap();
        std::fs::create_dir_all(&music).unwrap();
        let cover = music.join("cover.jpg");
        std::fs::write(&cover, "x").unwrap();
        std::fs::write(music.join("song.mp3"), "x").unwrap();
        // A path that starts with the cache's name but climbs out of it, and the folder itself.
        let sneaky = cache.join("..").join("music").join("cover.jpg");
        remove_art_in(&cache, &sneaky, None);
        remove_art_in(&cache, &cover, None);
        remove_art_in(&cache, &music, None);
        remove_art_in(&cache, &cache, None);
        assert!(cover.exists() && music.join("song.mp3").exists() && cache.exists());
        // The picture in use stays; a made one goes, its folder only when empty.
        let own = cache.join("key").join("art-1-1.jpg");
        let other = cache.join("key").join("art-1-2.jpg");
        std::fs::write(&own, "x").unwrap();
        std::fs::write(&other, "x").unwrap();
        remove_art_in(&cache, &own, Some(&own));
        assert!(own.exists());
        remove_art_in(&cache, &other, Some(&own));
        assert!(!other.exists() && cache.join("key").exists());
        remove_art_in(&cache, &own, None);
        assert!(!cache.join("key").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_cached_picture_is_renamed_for_its_request_and_a_folder_cover_is_left() {
        let base = std::env::temp_dir().join(format!("lanterna-claim-{}", std::process::id()));
        let cache = base.join("cache");
        std::fs::create_dir_all(cache.join("key")).unwrap();
        std::fs::create_dir_all(base.join("music")).unwrap();
        let cached = cache.join("key").join("cover.jpg");
        std::fs::write(&cached, "x").unwrap();
        let mine = claim(&cache, &cached, 7).unwrap();
        assert!(mine.ends_with(format!("art-{}-7.jpg", std::process::id())) && mine.exists());
        assert!(!cached.exists());
        let beside = base.join("music").join("cover.jpg");
        std::fs::write(&beside, "x").unwrap();
        assert_eq!(claim(&cache, &beside, 8).unwrap(), beside);
        assert!(beside.exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn metadata_without_a_file_names_no_track() {
        let m = metadata(None);
        assert_eq!(m.len(), 1);
        assert_eq!(m["mpris:trackid"].str(), Some(NO_TRACK));
        let mut no_art = track();
        no_art.art_url = None;
        assert!(!metadata(Some(&no_art)).contains_key("mpris:artUrl"));
    }

    fn snap() -> Snapshot {
        Snapshot {
            status: Status::Playing,
            track_rev: 1,
            has_media: true,
            volume: 100,
            rate: 1000,
            can_previous: false,
            can_next: true,
        }
    }

    #[test]
    fn only_differences_are_reported() {
        let a = snap();
        assert!(changed(&a, &a).is_empty());
        let b = Snapshot {
            status: Status::Paused,
            volume: 80,
            ..a
        };
        assert_eq!(changed(&a, &b), ["PlaybackStatus", "Volume"]);
        let c = Snapshot {
            has_media: false,
            track_rev: 2,
            can_next: false,
            ..a
        };
        assert_eq!(
            changed(&a, &c),
            ["Metadata", "CanGoNext", "CanPlay", "CanPause", "CanSeek"]
        );
    }

    #[test]
    fn a_jump_is_a_seek_normal_progress_is_not() {
        assert!(!is_seek(10.0, true, 1.0, 0.5, 10.5));
        assert!(!is_seek(10.0, true, 2.0, 1.0, 12.0));
        assert!(is_seek(10.0, true, 1.0, 0.5, 40.0));
        assert!(!is_seek(10.0, false, 1.0, 5.0, 10.0));
        assert!(is_seek(10.0, false, 1.0, 5.0, 15.0));
        // A stall is not a seek; going back is.
        assert!(!is_seek(0.0, true, 1.0, 3.0, 0.4));
        assert!(is_seek(20.0, true, 1.0, 0.5, 5.0));
        // A stall is not a seek; going back is.
        assert!(!is_seek(0.0, true, 1.0, 3.0, 0.4));
        assert!(is_seek(20.0, true, 1.0, 0.5, 5.0));
    }

    #[test]
    fn mime_types_come_from_the_desktop_file() {
        let m = mime_types();
        assert!(m.iter().any(|t| t == "video/mp4"));
        assert!(m.iter().all(|t| !t.is_empty() && !t.contains(';')));
    }
}
