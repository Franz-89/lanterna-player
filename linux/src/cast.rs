//! TV casting, the parts that do not draw anything: which network interfaces to search from, the
//! list of TVs found, the start-up flow (encoders, controller) that runs on a worker thread, and
//! the pure decision logic of the cast mode (what a stream of TV events means for the window).
//!
//! Results from the worker threads travel to the main loop as [`CastEvent`]s through [`Events`];
//! `cast/ui.rs` applies them.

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

use crate::i18n::Key;

mod discovery;
mod events;
mod machine;
mod media_keys;
mod network;
mod sleep_guard;
mod state;

pub(crate) use discovery::*;
pub(crate) use events::*;
pub(crate) use machine::*;
pub(crate) use media_keys::*;
pub(crate) use network::*;
pub(crate) use sleep_guard::*;
pub(crate) use state::*;

#[cfg(test)]
mod tests;
pub(crate) mod ui;
