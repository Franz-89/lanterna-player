//! Loopback HTTP helpers for casting and address playback tests.

use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;

use lanterna_core::engine::mpv::{Mpv, MpvLib};
use lanterna_core::{CastServer, ServerConfig};

/// Reports whether the test libmpv can open HTTP streams.
pub fn mpv_has_http(dll: &Path) -> bool {
    let mpv = Mpv::new(MpvLib::load(dll).unwrap(), &[]).unwrap();
    let protocols = mpv.get_property_node("protocol-list").unwrap();
    let supported = protocols
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| entry.as_str() == Some("http"));
    if !supported {
        eprintln!("SKIPPED: this libmpv has no HTTP support");
    }
    supported
}

/// Starts a file server accessible only from the test machine.
pub fn loopback_file_server() -> CastServer {
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    CastServer::start(ServerConfig {
        bind_ip: loopback,
        allowed_peers: vec![loopback],
    })
    .unwrap()
}

/// Splits `http://host:port/path` into `host:port` and `/path`.
pub fn host_port(url: &str) -> (String, String) {
    let rest = url.strip_prefix("http://").unwrap();
    let (hp, path) = rest.split_once('/').unwrap();
    (hp.to_string(), format!("/{path}"))
}
