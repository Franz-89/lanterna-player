//! SSDP discovery of UPnP MediaRenderers.

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::thread;
use std::time::{Duration, Instant};

/// Search target of a UPnP AV renderer.
pub const MEDIA_RENDERER: &str = "urn:schemas-upnp-org:device:MediaRenderer:1";
const MULTICAST_IP: Ipv4Addr = Ipv4Addr::new(239, 255, 255, 250);
const MULTICAST_PORT: u16 = 1900;

/// One answer to an `M-SEARCH`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Discovered {
    /// URL of the device description.
    pub location: String,
    /// `SERVER` header (empty when absent).
    pub server: String,
    /// `USN` header (empty when absent).
    pub usn: String,
    /// Address the answer came from.
    pub from: IpAddr,
}

/// The `M-SEARCH` datagram.
pub fn msearch_request(target: &str, mx: u32) -> String {
    format!("M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: {mx}\r\nST: {target}\r\n\r\n")
}

/// Parses a search answer. `None` for anything that is not a `200 OK` with a `LOCATION`.
pub fn parse_response(data: &[u8], from: IpAddr) -> Option<Discovered> {
    let text = String::from_utf8_lossy(data);
    let mut lines = text.split("\r\n").flat_map(|l| l.split('\n'));
    let status = lines.next()?;
    if !status.starts_with("HTTP/1.") || status.split_whitespace().nth(1) != Some("200") {
        return None;
    }
    let (mut location, mut server, mut usn, mut st) = (None, String::new(), String::new(), String::new());
    for line in lines {
        let Some((k, v)) = line.split_once(':') else { continue };
        let v = v.trim();
        match k.trim().to_ascii_lowercase().as_str() {
            "location" => location = Some(v.to_string()),
            "server" => server = v.to_string(),
            "usn" => usn = v.to_string(),
            "st" => st = v.to_string(),
            _ => {}
        }
    }
    // Some devices (a Philips Hue bridge, for one) answer every search with their root device: keep only
    // answers about a MediaRenderer.
    if !st.contains("MediaRenderer") && !usn.contains("MediaRenderer") {
        return None;
    }
    let location = location.filter(|l| !l.is_empty())?;
    Some(Discovered { location, server, usn, from })
}

/// The device part of a USN (`uuid:...` before `::`), the identity of a device across its services.
fn usn_device(usn: &str) -> &str {
    usn.split("::").next().unwrap_or(usn)
}

fn search_on(local: Ipv4Addr, timeout: Duration) -> Vec<Discovered> {
    let sock = match UdpSocket::bind(SocketAddr::new(local.into(), 0)) {
        Ok(s) => s,
        Err(e) => {
            log::warn!("ssdp: cannot bind {local}: {e}");
            return Vec::new();
        }
    };
    let _ = sock.set_multicast_ttl_v4(2);
    let request = msearch_request(MEDIA_RENDERER, 2);
    let dest = SocketAddr::new(MULTICAST_IP.into(), MULTICAST_PORT);
    for i in 0..2 {
        if let Err(e) = sock.send_to(request.as_bytes(), dest) {
            log::warn!("ssdp: send from {local} failed: {e}");
            return Vec::new();
        }
        if i == 0 {
            thread::sleep(Duration::from_millis(100));
        }
    }
    let deadline = Instant::now() + timeout;
    let mut found = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        let _ = sock.set_read_timeout(Some(left.min(Duration::from_millis(250))));
        match sock.recv_from(&mut buf) {
            Ok((n, addr)) => {
                if let Some(d) = parse_response(&buf[..n], addr.ip()) {
                    log::debug!("ssdp: {} at {}", d.server, d.location);
                    found.push(d);
                }
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            // Windows reports ICMP "port unreachable" of an earlier datagram as a reset.
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => {}
            Err(e) => {
                log::warn!("ssdp: receive on {local} failed: {e}");
                break;
            }
        }
    }
    found
}

/// Searches for MediaRenderers from each of the given local addresses (one socket per address, so
/// the system uses that network interface; the caller passes the LAN adapters). Two `M-SEARCH`
/// datagrams per address with MX 2; collects answers until `timeout`. Devices are deduplicated by
/// USN and location.
pub fn discover(local_ips: &[Ipv4Addr], timeout: Duration) -> Vec<Discovered> {
    let handles: Vec<_> = local_ips.iter().map(|&ip| thread::spawn(move || search_on(ip, timeout))).collect();
    let mut seen_usn = HashSet::new();
    let mut seen_loc = HashSet::new();
    let mut out = Vec::new();
    for h in handles {
        for d in h.join().unwrap_or_default() {
            let device = usn_device(&d.usn).to_string();
            if !seen_loc.insert(d.location.clone()) || (!device.is_empty() && !seen_usn.insert(device)) {
                continue;
            }
            out.push(d);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const LG: &[u8] = b"HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age=1800\r\nDATE: Thu, 17 Dec 2026 14:00:00 GMT\r\nEXT:\r\nLOCATION: http://192.168.50.9:1819/\r\nSERVER: Linux/4.4 UPnP/1.0 webOS/4.0\r\nST: urn:schemas-upnp-org:device:MediaRenderer:1\r\nUSN: uuid:00000000-0000-4000-8000-000000000001::urn:schemas-upnp-org:device:MediaRenderer:1\r\n\r\n";

    #[test]
    fn parses_a_response() {
        let from: IpAddr = "192.168.50.9".parse().unwrap();
        let d = parse_response(LG, from).unwrap();
        assert_eq!(d.location, "http://192.168.50.9:1819/");
        assert_eq!(d.server, "Linux/4.4 UPnP/1.0 webOS/4.0");
        assert!(d.usn.starts_with("uuid:00000000"));
        assert_eq!(d.from, from);
        assert_eq!(usn_device(&d.usn), "uuid:00000000-0000-4000-8000-000000000001");
    }

    #[test]
    fn header_names_are_case_insensitive_and_junk_is_rejected() {
        let from: IpAddr = "10.0.0.2".parse().unwrap();
        let d = parse_response(
            b"HTTP/1.1 200 OK\r\nlocation: http://10.0.0.2:80/d.xml\r\nServer: x\r\nst: urn:schemas-upnp-org:device:MediaRenderer:1\r\n\r\n",
            from,
        )
        .unwrap();
        assert_eq!((d.location.as_str(), d.server.as_str(), d.usn.as_str()), ("http://10.0.0.2:80/d.xml", "x", ""));
        // A root device answering a MediaRenderer search (a Philips Hue bridge does) is not a renderer.
        let hue = b"HTTP/1.1 200 OK\r\nLOCATION: http://10.0.0.3:80/description.xml\r\nST: upnp:rootdevice\r\nUSN: uuid:2f402f80::upnp:rootdevice\r\n\r\n";
        assert!(parse_response(hue, from).is_none());
        assert!(parse_response(b"NOTIFY * HTTP/1.1\r\nLOCATION: http://x/\r\n\r\n", from).is_none());
        assert!(parse_response(b"HTTP/1.1 200 OK\r\nSERVER: x\r\n\r\n", from).is_none());
        assert!(parse_response(b"HTTP/1.1 404 Not Found\r\nLOCATION: http://x/\r\n\r\n", from).is_none());
        assert!(parse_response(b"\xff\xfe", from).is_none());
    }

    #[test]
    fn request_format() {
        let r = msearch_request(MEDIA_RENDERER, 2);
        assert!(r.starts_with("M-SEARCH * HTTP/1.1\r\n"));
        assert!(r.contains("MAN: \"ssdp:discover\"\r\n") && r.contains("MX: 2\r\n") && r.contains(&format!("ST: {MEDIA_RENDERER}\r\n")));
        assert!(r.ends_with("\r\n\r\n"));
    }
}
