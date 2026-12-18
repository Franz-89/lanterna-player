//! A small HTTP/1.1 client over `std::net::TcpStream`, for servers on this PC only (`whisper-server`,
//! `llama-server`): `Connection: close`, `Content-Length` and chunked responses, bounded headers
//! and body, one deadline for the whole exchange. No TLS: [`parse_url`] and [`HttpTransport`] let
//! the app plug in WinHTTP for `https://` endpoints.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use super::SpeechError;

pub const MAX_HEADER_BYTES: usize = 16 * 1024;
pub const MAX_BODY_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    /// Header names are lowercased.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k == &name.to_ascii_lowercase()).map(|(_, v)| v.as_str())
    }

    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// The body as text, cut to `max` characters, for error messages.
    pub fn body_excerpt(&self, max: usize) -> String {
        String::from_utf8_lossy(&self.body).chars().take(max).collect()
    }

    /// Turns a non-2xx answer into an error.
    pub fn error_for_status(self) -> Result<Self, SpeechError> {
        if self.is_success() { Ok(self) } else { Err(SpeechError::Status { code: self.status, body: self.body_excerpt(300) }) }
    }
}

/// One part of a multipart/form-data body.
#[derive(Debug, Clone, Copy)]
pub struct Field<'a> {
    pub name: &'a str,
    pub filename: Option<&'a str>,
    pub content_type: Option<&'a str>,
    pub data: &'a [u8],
}

impl<'a> Field<'a> {
    pub fn text(name: &'a str, value: &'a str) -> Self {
        Self { name, filename: None, content_type: None, data: value.as_bytes() }
    }
}

/// Builds a multipart/form-data body; the boundary must not occur in the data.
pub fn build_multipart(boundary: &str, fields: &[Field]) -> Vec<u8> {
    let mut out = Vec::new();
    for f in fields {
        out.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"", f.name).as_bytes());
        if let Some(name) = f.filename {
            out.extend_from_slice(format!("; filename=\"{name}\"").as_bytes());
        }
        out.extend_from_slice(b"\r\n");
        if let Some(ct) = f.content_type {
            out.extend_from_slice(format!("Content-Type: {ct}\r\n").as_bytes());
        }
        out.extend_from_slice(b"\r\n");
        out.extend_from_slice(f.data);
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    out
}

/// Remaining time of one exchange.
#[derive(Clone, Copy)]
struct Deadline(Instant);

impl Deadline {
    fn left(self) -> Result<Duration, SpeechError> {
        let left = self.0.saturating_duration_since(Instant::now());
        if left.is_zero() { Err(SpeechError::Timeout) } else { Ok(left) }
    }
}

/// A stream whose every read and write is limited by the deadline.
struct Limited {
    stream: TcpStream,
    deadline: Deadline,
}

impl Read for Limited {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self.deadline.left().map_err(|_| std::io::ErrorKind::TimedOut)?;
        self.stream.set_read_timeout(Some(left))?;
        self.stream.read(buf)
    }
}

impl Write for Limited {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let left = self.deadline.left().map_err(|_| std::io::ErrorKind::TimedOut)?;
        self.stream.set_write_timeout(Some(left))?;
        self.stream.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.stream.flush()
    }
}

/// Reads up to and including `\n`, failing when the line is longer than `budget`.
fn read_line_limited<R: BufRead>(reader: &mut R, budget: &mut usize) -> Result<Vec<u8>, SpeechError> {
    let mut line = Vec::new();
    let n = reader.by_ref().take(*budget as u64 + 1).read_until(b'\n', &mut line)?;
    if n > *budget {
        return Err(SpeechError::Http("header too large".into()));
    }
    if n == 0 || line.last() != Some(&b'\n') {
        return Err(SpeechError::Http("connection closed early".into()));
    }
    *budget -= n;
    while matches!(line.last(), Some(b'\n' | b'\r')) {
        line.pop();
    }
    Ok(line)
}

fn read_exact_capped<R: Read>(reader: &mut R, out: &mut Vec<u8>, len: usize) -> Result<(), SpeechError> {
    if out.len() + len > MAX_BODY_BYTES {
        return Err(SpeechError::Http("body too large".into()));
    }
    let start = out.len();
    out.resize(start + len, 0);
    reader.read_exact(&mut out[start..]).map_err(|e| {
        if e.kind() == std::io::ErrorKind::UnexpectedEof { SpeechError::Http("connection closed early".into()) } else { e.into() }
    })
}

fn read_response<R: BufRead>(reader: &mut R) -> Result<HttpResponse, SpeechError> {
    let mut budget = MAX_HEADER_BYTES;
    let status_line = String::from_utf8_lossy(&read_line_limited(reader, &mut budget)?).into_owned();
    let mut parts = status_line.split_whitespace();
    let status = match (parts.next(), parts.next().and_then(|c| c.parse::<u16>().ok())) {
        (Some(v), Some(code)) if v.starts_with("HTTP/1.") => code,
        _ => return Err(SpeechError::Http(format!("bad status line: {status_line}"))),
    };
    let mut headers = Vec::new();
    loop {
        let line = read_line_limited(reader, &mut budget)?;
        if line.is_empty() {
            break;
        }
        let line = String::from_utf8_lossy(&line).into_owned();
        if let Some((k, v)) = line.split_once(':') {
            headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
        }
    }
    let header = |name: &str| headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str());
    let mut body = Vec::new();
    if status == 204 || status == 304 || (100..200).contains(&status) {
    } else if header("transfer-encoding").is_some_and(|v| v.to_ascii_lowercase().contains("chunked")) {
        loop {
            let mut budget = 1024;
            let line = String::from_utf8_lossy(&read_line_limited(reader, &mut budget)?).into_owned();
            let size_text = line.split(';').next().unwrap_or("").trim();
            let size = usize::from_str_radix(size_text, 16).map_err(|_| SpeechError::Http(format!("bad chunk size: {size_text}")))?;
            if size == 0 {
                // Trailers, up to the blank line.
                let mut budget = MAX_HEADER_BYTES;
                while !read_line_limited(reader, &mut budget)?.is_empty() {}
                break;
            }
            read_exact_capped(reader, &mut body, size)?;
            let mut budget = 8;
            if !read_line_limited(reader, &mut budget)?.is_empty() {
                return Err(SpeechError::Http("bad chunk end".into()));
            }
        }
    } else if let Some(len) = header("content-length") {
        let len: usize = len.parse().map_err(|_| SpeechError::Http(format!("bad content-length: {len}")))?;
        read_exact_capped(reader, &mut body, len)?;
    } else {
        reader.by_ref().take(MAX_BODY_BYTES as u64 + 1).read_to_end(&mut body)?;
        if body.len() > MAX_BODY_BYTES {
            return Err(SpeechError::Http("body too large".into()));
        }
    }
    Ok(HttpResponse { status, headers, body })
}

/// One request to `127.0.0.1:<port>`. `Connection: close`; the whole exchange must finish within `timeout`.
fn request(port: u16, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8], timeout: Duration) -> Result<HttpResponse, SpeechError> {
    let deadline = Deadline(Instant::now() + timeout);
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let stream = TcpStream::connect_timeout(&addr, deadline.left()?).map_err(|e| match e.kind() {
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => SpeechError::Timeout,
        _ => SpeechError::Io(format!("cannot connect to 127.0.0.1:{port}: {e}")),
    })?;
    let _ = stream.set_nodelay(true);
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nAccept: */*\r\n");
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    if method != "GET" || !body.is_empty() {
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    let mut stream = Limited { stream, deadline };
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()?;
    read_response(&mut BufReader::new(stream))
}

/// `GET path`.
pub fn http_get(port: u16, path: &str, headers: &[(&str, &str)], timeout: Duration) -> Result<HttpResponse, SpeechError> {
    request(port, "GET", path, headers, &[], timeout)
}

/// `POST path` with a JSON body.
pub fn http_post_json(port: u16, path: &str, headers: &[(&str, &str)], json: &[u8], timeout: Duration) -> Result<HttpResponse, SpeechError> {
    let mut all = vec![("Content-Type", "application/json")];
    all.extend_from_slice(headers);
    request(port, "POST", path, &all, json, timeout)
}

/// `POST path` with multipart/form-data.
pub fn http_post_multipart(port: u16, path: &str, headers: &[(&str, &str)], fields: &[Field], timeout: Duration) -> Result<HttpResponse, SpeechError> {
    let boundary = format!("----lanterna{:016x}", super::boundary_seed());
    let body = build_multipart(&boundary, fields);
    let content_type = format!("multipart/form-data; boundary={boundary}");
    let mut all = vec![("Content-Type", content_type.as_str())];
    all.extend_from_slice(headers);
    request(port, "POST", path, &all, &body, timeout)
}

/// A URL split into the parts the transports need.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedUrl {
    pub https: bool,
    pub host: String,
    pub port: u16,
    /// Path and query, at least `/`.
    pub path: String,
}

/// Parses `http://host[:port][/path]` and `https://...`; no userinfo, no fragment.
pub fn parse_url(url: &str) -> Option<ParsedUrl> {
    let (https, rest) = match url.trim().split_once("://")? {
        ("http", rest) => (false, rest),
        ("https", rest) => (true, rest),
        _ => return None,
    };
    let (authority, path) = match rest.find(['/', '?']) {
        Some(i) if rest.as_bytes()[i] == b'/' => (&rest[..i], rest[i..].to_string()),
        Some(i) => (&rest[..i], format!("/{}", &rest[i..])),
        None => (rest, "/".to_string()),
    };
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let default_port = if https { 443 } else { 80 };
    let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
        let (host, after) = v6.split_once(']')?;
        (host, if after.is_empty() { default_port } else { after.strip_prefix(':')?.parse().ok()? })
    } else if let Some((host, port)) = authority.rsplit_once(':') {
        (host, port.parse().ok()?)
    } else {
        (authority, default_port)
    };
    (!host.is_empty() && port != 0).then(|| ParsedUrl { https, host: host.to_string(), port, path: path.split('#').next().unwrap_or("/").to_string() })
}

/// True for the hosts a plain-HTTP transport may talk to.
/// `url` as it may appear in a log or an error: without the user name and password in front of the host,
/// the query and the fragment (a key can travel in any of them).
pub fn safe_url(url: &str) -> String {
    let url = url.trim();
    let url = url.split(['?', '#']).next().unwrap_or("");
    let (scheme, rest) = url.split_once("://").map_or(("", url), |(s, r)| (s, r));
    let (authority, path) = rest.split_once('/').map_or((rest, ""), |(a, p)| (a, p));
    let host = authority.rsplit('@').next().unwrap_or("");
    let prefix = if scheme.is_empty() { String::new() } else { format!("{scheme}://") };
    if path.is_empty() { format!("{prefix}{host}") } else { format!("{prefix}{host}/{path}") }
}

pub fn is_loopback_host(host: &str) -> bool {
    matches!(host.to_ascii_lowercase().as_str(), "127.0.0.1" | "localhost" | "::1")
}

#[cfg(test)]
pub(crate) mod test_server {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread::JoinHandle;

    /// Serves one connection: reads the whole request (headers and Content-Length body), sends
    /// `response` (raw bytes), and returns the request it got through the handle.
    pub fn serve_once(response: Vec<u8>) -> (u16, JoinHandle<Vec<u8>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut req = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = stream.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                req.extend_from_slice(&buf[..n]);
                if let Some(end) = req.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&req[..end]).to_lowercase();
                    let len = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(0);
                    if req.len() >= end + 4 + len {
                        break;
                    }
                }
            }
            let _ = stream.write_all(&response);
            let _ = stream.flush();
            req
        });
        (port, handle)
    }

    pub fn ok_json(body: &str) -> Vec<u8> {
        format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::test_server::*;
    use super::*;

    const T: Duration = Duration::from_secs(5);

    #[test]
    fn get_with_content_length() {
        let (port, server) = serve_once(ok_json("{\"a\":1}"));
        let r = http_get(port, "/health", &[("X-Test", "1")], T).unwrap();
        assert_eq!((r.status, r.body.as_slice()), (200, &b"{\"a\":1}"[..]));
        assert_eq!(r.header("Content-Type"), Some("application/json"));
        let req = String::from_utf8(server.join().unwrap()).unwrap();
        assert!(req.starts_with("GET /health HTTP/1.1\r\nHost: 127.0.0.1:"));
        assert!(req.contains("X-Test: 1\r\n") && req.contains("Connection: close"));
    }

    #[test]
    fn chunked_response_with_extension_and_trailer() {
        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5;x=y\r\nhello\r\n6\r\n world\r\n0\r\nTrailer: t\r\n\r\n".to_vec();
        let (port, _s) = serve_once(raw);
        assert_eq!(http_get(port, "/", &[], T).unwrap().body, b"hello world");
    }

    #[test]
    fn body_until_close_and_no_body_statuses() {
        let (port, _s) = serve_once(b"HTTP/1.0 200 OK\r\n\r\nrest of it".to_vec());
        assert_eq!(http_get(port, "/", &[], T).unwrap().body, b"rest of it");
        let (port, _s) = serve_once(b"HTTP/1.1 204 No Content\r\n\r\n".to_vec());
        let r = http_get(port, "/", &[], T).unwrap();
        assert!(r.is_success() && r.body.is_empty());
    }

    #[test]
    fn error_status_carries_the_body() {
        let (port, _s) = serve_once(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 7\r\n\r\nloading".to_vec());
        let err = http_get(port, "/", &[], T).unwrap().error_for_status().unwrap_err();
        assert_eq!(err, SpeechError::Status { code: 503, body: "loading".into() });
    }

    #[test]
    fn post_json_sends_headers_and_body() {
        let (port, server) = serve_once(ok_json("{}"));
        http_post_json(port, "/v1/x", &[("Authorization", "Bearer k")], b"{\"q\":1}", T).unwrap();
        let req = String::from_utf8(server.join().unwrap()).unwrap();
        assert!(req.starts_with("POST /v1/x HTTP/1.1\r\n"));
        assert!(req.contains("Content-Type: application/json\r\n") && req.contains("Authorization: Bearer k\r\n"));
        assert!(req.contains("Content-Length: 7\r\n") && req.ends_with("\r\n\r\n{\"q\":1}"));
    }

    #[test]
    fn post_multipart_builds_parts() {
        let (port, server) = serve_once(ok_json("{}"));
        let fields = [Field { name: "file", filename: Some("a.wav"), content_type: Some("audio/wav"), data: b"RIFFdata" }, Field::text("temperature", "0.0")];
        http_post_multipart(port, "/inference", &[], &fields, T).unwrap();
        let req = String::from_utf8(server.join().unwrap()).unwrap();
        let boundary = req.split("boundary=").nth(1).unwrap().split("\r\n").next().unwrap().to_string();
        assert!(req.contains(&format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.wav\"\r\nContent-Type: audio/wav\r\n\r\nRIFFdata\r\n")));
        assert!(req.contains("name=\"temperature\"\r\n\r\n0.0\r\n"));
        assert!(req.ends_with(&format!("--{boundary}--\r\n")));
    }

    #[test]
    fn oversized_headers_and_garbage_are_refused() {
        let mut raw = b"HTTP/1.1 200 OK\r\nX-Big: ".to_vec();
        raw.extend(std::iter::repeat_n(b'a', MAX_HEADER_BYTES));
        raw.extend_from_slice(b"\r\n\r\n");
        let (port, _s) = serve_once(raw);
        assert_eq!(http_get(port, "/", &[], T).unwrap_err(), SpeechError::Http("header too large".into()));
        let (port, _s) = serve_once(b"garbage\r\n\r\n".to_vec());
        assert!(matches!(http_get(port, "/", &[], T), Err(SpeechError::Http(_))));
        let (port, _s) = serve_once(b"HTTP/1.1 200 OK\r\nContent-Length: 50\r\n\r\nshort".to_vec());
        assert!(matches!(http_get(port, "/", &[], T), Err(SpeechError::Http(_))));
        let (port, _s) = serve_once(b"HTTP/1.1 200 OK\r\nContent-Length: 999999999\r\n\r\n".to_vec());
        assert!(matches!(http_get(port, "/", &[], T), Err(SpeechError::Http(_))));
    }

    #[test]
    fn a_silent_server_times_out_and_a_closed_port_is_an_io_error() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let started = Instant::now();
        assert_eq!(http_get(port, "/", &[], Duration::from_millis(300)).unwrap_err(), SpeechError::Timeout);
        assert!(started.elapsed() < Duration::from_secs(3));
        drop(listener);
        assert!(matches!(http_get(port, "/", &[], T), Err(SpeechError::Io(_))));
    }

    #[test]
    fn url_parsing() {
        let u = parse_url("http://127.0.0.1:8080/v1").unwrap();
        assert_eq!((u.https, u.host.as_str(), u.port, u.path.as_str()), (false, "127.0.0.1", 8080, "/v1"));
        let u = parse_url("https://api.example.com").unwrap();
        assert_eq!((u.https, u.port, u.path.as_str()), (true, 443, "/"));
        assert_eq!(parse_url("http://[::1]:9/x?y=1#z").unwrap().host, "::1");
        assert_eq!(parse_url("http://localhost?x=1").unwrap().path, "/?x=1");
        for bad in ["ftp://x", "localhost:80", "http://", "http://u:p@h/", "http://h:0/", "http://h:x/"] {
            assert!(parse_url(bad).is_none(), "{bad}");
        }
        assert!(is_loopback_host("LocalHost") && is_loopback_host("127.0.0.1") && !is_loopback_host("10.0.0.1"));
    }

    #[test]
    fn a_logged_url_has_no_credentials_query_or_fragment() {
        assert_eq!(safe_url("https://user:pass@api.example.com:8443/v1/chat?key=sk-1&x=2#frag"), "https://api.example.com:8443/v1/chat");
        assert_eq!(safe_url(" http://127.0.0.1:11434/v1 "), "http://127.0.0.1:11434/v1");
        assert_eq!(safe_url("https://host?token=abc"), "https://host");
        assert_eq!(safe_url("https://a@b@host/x"), "https://host/x");
        assert_eq!(safe_url("not a url?secret"), "not a url");
    }
}
