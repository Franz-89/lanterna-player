//! DLNA (UPnP AV) control point: finds MediaRenderers on the LAN (SSDP), reads their description,
//! and drives AVTransport / RenderingControl / ConnectionManager over SOAP.
//!
//! Layers, from the bottom: [`http_client`] (tiny blocking HTTP/1.1) and the private `xml` helpers,
//! [`ssdp`], [`description`], [`soap`], [`didl`], [`renderer`] (blocking calls) and [`session`]
//! (worker thread and poller so the UI never blocks). Everything is std only.

use thiserror::Error;

mod xml;

pub mod description;
pub mod didl;
pub mod http_client;
pub mod renderer;
pub mod session;
pub mod soap;
pub mod ssdp;
pub mod time;

pub use description::{RendererInfo, ServiceInfo};
pub use didl::{DidlClass, DidlItem};
pub use renderer::{PositionInfo, Renderer, TransportState};
pub use session::{CastSession, Command, CommandKind, SessionListener};
pub use ssdp::Discovered;

/// UPnP error 701: the action is not allowed in the current transport state.
pub const UPNP_TRANSITION_NOT_AVAILABLE: u32 = 701;
/// UPnP error 710: the seek mode is not supported.
pub const UPNP_SEEK_MODE_NOT_SUPPORTED: u32 = 710;
/// UPnP error 716: the resource was not found.
pub const UPNP_RESOURCE_NOT_FOUND: u32 = 716;

/// Result alias of this module.
pub type Result<T> = std::result::Result<T, DlnaError>;

/// Every failure of the DLNA control point. Plain data only.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum DlnaError {
    /// Socket or other i/o problem.
    #[error("network error: {0}")]
    Io(String),
    /// Connecting or waiting for the answer took too long.
    #[error("timed out")]
    Timeout,
    /// The server answered with an HTTP error status that carries no UPnP fault.
    #[error("HTTP status {status}")]
    Http { status: u16 },
    /// The renderer answered with a UPnP fault (701 transition not available, 710 seek mode not
    /// supported, 716 resource not found, ...).
    #[error("UPnP error {code}: {description}")]
    Upnp { code: u32, description: String },
    /// The answer could not be understood.
    #[error("invalid response: {0}")]
    Parse(String),
    /// A URL could not be used.
    #[error("invalid URL: {0}")]
    InvalidUrl(String),
    /// The renderer lacks the service needed for this call.
    #[error("not supported by the renderer: {0}")]
    Unsupported(String),
}

impl From<std::io::Error> for DlnaError {
    fn from(e: std::io::Error) -> Self {
        match e.kind() {
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => DlnaError::Timeout,
            _ => DlnaError::Io(e.to_string()),
        }
    }
}
