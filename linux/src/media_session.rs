//! MPRIS: the standard way Linux desktops talk to media players. It puts Lanterna on the session
//! bus as `org.mpris.MediaPlayer2.lanterna`, so the keyboard's media keys and GNOME's media
//! controls can play, pause, skip and seek, and show the title, the position and a picture of the
//! video. Built on GIO's own D-Bus API (no extra crates), on the main thread.
//!
//! Mirrors the Windows media overlay and the Mac's Now Playing: the same commands, "next" and
//! "previous" enabled by the folder playlist, the title of the window, and a thumbnail at 10 % of the
//! duration made by the core's generator off the main thread.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gtk::prelude::*;
use gtk::{gio, glib};
use lanterna_core::media::address;
use lanterna_core::media::profile::{Artwork, Renderer};
use lanterna_core::{MediaInfo, MediaProfile, ThumbnailGenerator, engine::mpv::MpvLib};

use crate::app::controller::{Controller, Update};
use crate::app::startup;
use crate::cast::{self, MediaKey};
use crate::panels::photo_edit;
use crate::window;

mod artwork;
mod dbus;
mod model;

use artwork::*;
pub(crate) use dbus::*;
pub(crate) use model::*;

const BUS_NAME: &str = "org.mpris.MediaPlayer2.lanterna";
const OBJECT_PATH: &str = "/org/mpris/MediaPlayer2";
const ROOT_IFACE: &str = "org.mpris.MediaPlayer2";
const PLAYER_IFACE: &str = "org.mpris.MediaPlayer2.Player";
const PROPS_IFACE: &str = "org.freedesktop.DBus.Properties";
const NO_TRACK: &str = "/org/mpris/MediaPlayer2/TrackList/NoTrack";
const APP_ID: &str = "io.github.franz_89.lanterna-player";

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

#[cfg(test)]
mod tests;
