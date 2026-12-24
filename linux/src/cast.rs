//! TV casting, the parts that do not draw anything. The cast mode itself is the core's
//! (`lanterna_core::cast::session`); here are which network interfaces to search from, the ffmpeg to use, the
//! texts, the media keys and the way from the worker threads to the main loop. `cast/ui.rs` is the window's side.

use std::collections::VecDeque;
use std::net::{IpAddr, Ipv4Addr};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use gtk::glib;
use gtk::prelude::*;
use lanterna_core::cast::interfaces::{home_networks, interfaces};
use lanterna_core::cast::local_ip_towards;
use lanterna_core::cast::session::{Cast, CastEvent, Sink};

mod events;
mod machine;
mod media_keys;
mod network;
mod sleep_guard;
mod state;

pub(crate) use events::*;
pub(crate) use machine::*;
pub(crate) use media_keys::*;
pub(crate) use network::*;
pub(crate) use sleep_guard::*;
pub(crate) use state::*;

#[cfg(test)]
mod tests;
pub(crate) mod ui;
