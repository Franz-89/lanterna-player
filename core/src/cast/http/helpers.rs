//! Small helpers of the server: status text, response head, peer filter, tokens.

use super::*;

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        204 => "No Content",
        206 => "Partial Content",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        415 => "Unsupported Media Type",
        416 => "Range Not Satisfiable",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Unknown",
    }
}

/// Answers `status` and closes without serving. The request is drained first: closing a socket with
/// unread data makes Windows send a reset, and the client can lose the answer. The drain is capped
/// in bytes (16 KiB) and in total time, so a client that trickles bytes cannot hold the thread.
pub(super) fn refuse(mut stream: TcpStream, status: u16) {
    let _ = stream.write_all(&build_head(
        status,
        &[
            ("Content-Length", "0".into()),
            ("Cache-Control", "no-store".into()),
        ],
    ));
    let _ = stream.shutdown(Shutdown::Write);
    let deadline = Instant::now() + REFUSE_DRAIN_LIMIT;
    let mut buf = [0u8; 4096];
    let mut left: usize = 16 * 1024;
    while left > 0 {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        let _ = stream.set_read_timeout(Some(remaining.max(Duration::from_millis(1))));
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => left = left.saturating_sub(n),
        }
    }
}

/// Serialises a status line and headers (`Connection: close` is always added).
pub(crate) fn build_head(status: u16, headers: &[(&str, String)]) -> Vec<u8> {
    let mut s = format!("HTTP/1.1 {status} {}\r\n", reason(status));
    for (k, v) in headers {
        s.push_str(k);
        s.push_str(": ");
        s.push_str(v);
        s.push_str("\r\n");
    }
    s.push_str("Connection: close\r\n\r\n");
    s.into_bytes()
}

pub(super) fn peer_allowed(allowed: &[IpAddr], ip: IpAddr) -> bool {
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(ip),
        v4 => v4,
    };
    allowed.contains(&ip)
}

/// A 128-bit token from the operating system's random source.
pub(super) fn random_token() -> String {
    let mut bytes = [0u8; 16];
    if getrandom::fill(&mut bytes).is_err() {
        return time_seeded_token();
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Only when the system has no random source: keys of this process mixed with the time.
fn time_seeded_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let local = 0u8;
    let mut out = String::with_capacity(32);
    for i in 0..2u64 {
        // RandomState carries per-process OS-seeded random keys.
        let mut h = RandomState::new().build_hasher();
        h.write_u128(nanos);
        h.write_u64(i);
        h.write_u32(std::process::id());
        h.write_usize(&local as *const u8 as usize);
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

pub(super) fn safe_ext(path: &Path, default: &str) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .filter(|e| !e.is_empty() && e.len() <= 8 && e.bytes().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or_else(|| default.to_string())
}

pub(super) use crate::common::util::lock;
