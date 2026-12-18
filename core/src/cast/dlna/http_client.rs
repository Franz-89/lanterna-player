//! Minimal blocking HTTP/1.1 client: GET and POST over a `TcpStream`, `Connection: close`,
//! `Content-Length`, chunked and read-to-end bodies. No TLS, no redirects.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use super::{DlnaError, Result};

/// Largest body accepted.
const MAX_BODY: usize = 16 * 1024 * 1024;
const MAX_HEAD: usize = 64 * 1024;
const CONNECT_CAP: Duration = Duration::from_secs(5);

/// An HTTP answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    /// A header value, name compared case-insensitively.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    /// The body as text (invalid UTF-8 is replaced).
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// A parsed `http://` URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedUrl {
    pub host: String,
    pub port: u16,
    /// Path and query, always starting with `/`.
    pub path: String,
}

impl ParsedUrl {
    fn host_header(&self) -> String {
        let host = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        if self.port == 80 { host } else { format!("{host}:{}", self.port) }
    }
}

/// Splits `http://host[:port][/path]` (IPv6 hosts in brackets).
pub fn parse_url(url: &str) -> Result<ParsedUrl> {
    let bad = || DlnaError::InvalidUrl(url.to_string());
    let rest = url.get(..7).filter(|p| p.eq_ignore_ascii_case("http://")).map(|_| &url[7..]).ok_or_else(bad)?;
    let (authority, path) = match rest.find(['/', '?']) {
        Some(i) if rest.as_bytes()[i] == b'/' => (&rest[..i], rest[i..].to_string()),
        Some(i) => (&rest[..i], format!("/{}", &rest[i..])),
        None => (rest, "/".to_string()),
    };
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
        let (h, after) = v6.split_once(']').ok_or_else(bad)?;
        let port = match after.strip_prefix(':') {
            Some(p) => p.parse().map_err(|_| bad())?,
            None => 80,
        };
        (h.to_string(), port)
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.parse().map_err(|_| bad())?),
            None => (authority.to_string(), 80),
        }
    };
    if host.is_empty() {
        return Err(bad());
    }
    Ok(ParsedUrl { host, port, path })
}

/// GET `url`.
pub fn get(url: &str, timeout: Duration) -> Result<HttpResponse> {
    request("GET", url, &[], &[], timeout)
}

/// POST `body` to `url` with extra headers.
pub fn post(url: &str, headers: &[(&str, &str)], body: &[u8], timeout: Duration) -> Result<HttpResponse> {
    request("POST", url, headers, body, timeout)
}

fn request(method: &str, url: &str, headers: &[(&str, &str)], body: &[u8], timeout: Duration) -> Result<HttpResponse> {
    let u = parse_url(url)?;
    let deadline = Instant::now() + timeout;
    let addrs: Vec<_> = (u.host.as_str(), u.port).to_socket_addrs()?.collect();
    let mut stream = None;
    let mut last = DlnaError::Io(format!("cannot resolve {}", u.host));
    for addr in addrs {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(DlnaError::Timeout);
        }
        match TcpStream::connect_timeout(&addr, left.min(CONNECT_CAP)) {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(e) => last = e.into(),
        }
    }
    let mut stream = stream.ok_or(last)?;
    let _ = stream.set_nodelay(true);
    let mut head = format!("{method} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nUser-Agent: Lanterna UPnP/1.0\r\n", u.path, u.host_header());
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    if method == "POST" {
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    stream.set_write_timeout(Some(timeout.max(Duration::from_millis(1))))?;
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    read_response(&mut stream, deadline, method == "HEAD")
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Decodes a chunked body. `None` when it is incomplete or malformed.
pub(crate) fn decode_chunked(data: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut pos = 0;
    loop {
        let line_end = pos + find(&data[pos..], b"\r\n")?;
        let line = std::str::from_utf8(&data[pos..line_end]).ok()?;
        let size = usize::from_str_radix(line.split(';').next()?.trim(), 16).ok()?;
        pos = line_end + 2;
        if size == 0 {
            // Trailers (if any) end with an empty line.
            return if data[pos..].starts_with(b"\r\n") || find(&data[pos..], b"\r\n\r\n").is_some() { Some(out) } else { None };
        }
        if out.len() + size > MAX_BODY || data.len() < pos + size + 2 {
            return None;
        }
        out.extend_from_slice(&data[pos..pos + size]);
        pos += size;
        if &data[pos..pos + 2] != b"\r\n" {
            return None;
        }
        pos += 2;
    }
}

fn read_response(stream: &mut TcpStream, deadline: Instant, head_only: bool) -> Result<HttpResponse> {
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    let mut head_len = None;
    let mut parsed: Option<(u16, Vec<(String, String)>)> = None;
    loop {
        if head_len.is_none() {
            if let Some(i) = find(&buf, b"\r\n\r\n") {
                head_len = Some(i + 4);
                parsed = Some(parse_head(&buf[..i])?);
            } else if buf.len() > MAX_HEAD {
                return Err(DlnaError::Parse("response header too large".into()));
            }
        }
        if let (Some(hl), Some((status, headers))) = (head_len, parsed.as_ref()) {
            let get = |n: &str| headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(n)).map(|(_, v)| v.as_str());
            let body = &buf[hl..];
            let chunked = get("transfer-encoding").is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));
            let done = if head_only || (100..200).contains(status) || *status == 204 || *status == 304 {
                Some(Vec::new())
            } else if chunked {
                decode_chunked(body)
            } else if let Some(len) = get("content-length").and_then(|v| v.trim().parse::<usize>().ok()) {
                if len > MAX_BODY {
                    return Err(DlnaError::Parse("response body too large".into()));
                }
                (body.len() >= len).then(|| body[..len].to_vec())
            } else {
                None
            };
            if let Some(body) = done {
                return Ok(HttpResponse { status: *status, headers: parsed.take().map(|p| p.1).unwrap_or_default(), body });
            }
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(DlnaError::Timeout);
        }
        stream.set_read_timeout(Some(left))?;
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            // Connection closed: whatever follows the head is the body.
            let (Some(hl), Some((status, headers))) = (head_len, parsed) else {
                return Err(DlnaError::Parse("connection closed before the response header".into()));
            };
            let chunked = headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("transfer-encoding") && v.to_ascii_lowercase().contains("chunked"));
            let body = if chunked {
                decode_chunked(&buf[hl..]).ok_or_else(|| DlnaError::Parse("truncated chunked body".into()))?
            } else {
                buf[hl..].to_vec()
            };
            return Ok(HttpResponse { status, headers, body });
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > MAX_BODY + MAX_HEAD {
            return Err(DlnaError::Parse("response too large".into()));
        }
    }
}

fn parse_head(head: &[u8]) -> Result<(u16, Vec<(String, String)>)> {
    let text = String::from_utf8_lossy(head);
    let mut lines = text.split("\r\n");
    let status_line = lines.next().unwrap_or("");
    let status = status_line
        .strip_prefix("HTTP/")
        .and_then(|s| s.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| DlnaError::Parse(format!("bad status line: {status_line}")))?;
    let headers = lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_string(), v.trim().to_string())).collect();
    Ok((status, headers))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn urls() {
        let u = parse_url("http://192.168.1.5:1819/a/b?x=1").unwrap();
        assert_eq!((u.host.as_str(), u.port, u.path.as_str()), ("192.168.1.5", 1819, "/a/b?x=1"));
        assert_eq!(parse_url("http://host").unwrap().path, "/");
        assert_eq!(parse_url("HTTP://host:80?q").unwrap().path, "/?q");
        let v6 = parse_url("http://[fe80::1]:8080/x").unwrap();
        assert_eq!((v6.host.as_str(), v6.port), ("fe80::1", 8080));
        assert_eq!(v6.host_header(), "[fe80::1]:8080");
        assert!(parse_url("https://host/").is_err());
        assert!(parse_url("http://:80/").is_err());
        assert!(parse_url("http://h:port/").is_err());
    }

    #[test]
    fn chunked_decoding() {
        assert_eq!(decode_chunked(b"5\r\nhello\r\n6;ext=1\r\n world\r\n0\r\n\r\n").unwrap(), b"hello world");
        assert!(decode_chunked(b"5\r\nhel").is_none());
        assert!(decode_chunked(b"5\r\nhello\r\n").is_none());
        assert!(decode_chunked(b"zz\r\n").is_none());
    }

    fn serve_once(reply: Vec<u8>) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut b = [0u8; 4096];
            let _ = s.read(&mut b);
            s.write_all(&reply).unwrap();
        });
        format!("http://127.0.0.1:{port}/x")
    }

    #[test]
    fn content_length_chunked_and_eof_bodies() {
        let t = Duration::from_secs(5);
        let r = get(&serve_once(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nX-A: b\r\n\r\nabcEXTRA".to_vec()), t).unwrap();
        assert_eq!((r.status, r.text().as_str(), r.header("x-a")), (200, "abc", Some("b")));
        let r = get(&serve_once(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nhi\r\n0\r\n\r\n".to_vec()), t).unwrap();
        assert_eq!(r.text(), "hi");
        let r = get(&serve_once(b"HTTP/1.0 500 Oops\r\n\r\nfault".to_vec()), t).unwrap();
        assert_eq!((r.status, r.text().as_str()), (500, "fault"));
    }

    #[test]
    fn read_timeout_and_refused() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/", l.local_addr().unwrap().port());
        let t0 = Instant::now();
        assert_eq!(get(&url, Duration::from_millis(300)).unwrap_err(), DlnaError::Timeout);
        assert!(t0.elapsed() < Duration::from_secs(3));
        drop(l);
        assert!(matches!(get(&url, Duration::from_secs(2)), Err(DlnaError::Io(_)) | Err(DlnaError::Timeout)));
    }
}
