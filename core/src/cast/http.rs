//! HTTP server that serves the cast media (file, sidecar subtitle, cover, live stream) to the TV.
//!
//! Design: std only, one thread per connection (at most [`MAX_CONNECTIONS`] for the TV and
//! [`MAX_REMOTE_CONNECTIONS`] for the phone remote), `Connection: close` after every response. Every URL is `/<token>/...` with a random per-server token, and only the
//! peers listed in [`ServerConfig::allowed_peers`] are served.

use std::collections::HashMap;
use std::collections::hash_map::RandomState;
use std::fs::File;
use std::hash::{BuildHasher, Hasher};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::net::{
    IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::error::{CoreError, Result};

/// Maximum number of simultaneous connections; extra ones get 503.
pub const MAX_CONNECTIONS: usize = 8;
/// Maximum number of simultaneous phone-remote connections, counted apart from the TV's.
pub const MAX_REMOTE_CONNECTIONS: usize = 6;
/// Copy buffer size.
const BUF_SIZE: usize = 256 * 1024;
/// A hint older than this is ignored.
pub const HINT_WINDOW: Duration = Duration::from_secs(3);
const MAX_REQUEST_HEAD: usize = 16 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// One write attempt to the TV waits this long; on a timeout the copy checks for cancel and tries
/// again (a paused TV stops reading, which must not end the connection).
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
/// A TV that reads nothing for this long is given up on (a pause longer than this ends the stream).
const WRITE_STALL_LIMIT: Duration = Duration::from_secs(60 * 60);
/// The refusal of a connection waits at most this long for the client to finish sending.
const REFUSE_DRAIN_LIMIT: Duration = Duration::from_millis(250);
/// Pause after a failed `accept`, so a persistent failure (no free descriptors) does not spin.
const ACCEPT_ERROR_PAUSE: Duration = Duration::from_millis(100);

pub(crate) const FEATURES_FILE: &str =
    "DLNA.ORG_OP=01;DLNA.ORG_CI=0;DLNA.ORG_FLAGS=01700000000000000000000000000000";
/// DLNA features of a live MPEG-TS video stream (byte seeking on an estimated length).
pub(crate) const FEATURES_LIVE: &str = "DLNA.ORG_PN=MPEG_TS_HD_NA;DLNA.ORG_OP=01;DLNA.ORG_CI=1;DLNA.ORG_FLAGS=01700000000000000000000000000000";
/// DLNA features of a live AAC (ADTS) audio stream: no profile name, only byte seeking.
pub(crate) const FEATURES_LIVE_AUDIO: &str =
    "DLNA.ORG_OP=01;DLNA.ORG_CI=1;DLNA.ORG_FLAGS=01700000000000000000000000000000";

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
    let any: IpAddr = if peer.is_ipv4() {
        Ipv4Addr::UNSPECIFIED.into()
    } else {
        Ipv6Addr::UNSPECIFIED.into()
    };
    let sock = UdpSocket::bind((any, 0))?;
    sock.connect((peer, 1900))?;
    Ok(sock.local_addr()?.ip())
}

mod helpers;
mod range;
pub mod remote;
mod request;
mod server;
mod shared;

pub(crate) use helpers::*;
pub(crate) use range::*;
use request::*;
pub use server::*;
pub(crate) use shared::CastLease;
pub use shared::LanHttp;

#[cfg(test)]
mod tests;
