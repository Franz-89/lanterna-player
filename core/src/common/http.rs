//! The one address parser and blocking HTTP/1.1 client of core, for servers that speak plain HTTP:
//! the speakers and TVs on the local network (DLNA) and the speech servers on this PC. No TLS.
//!
//! One request per connection (`Connection: close`). Responses are read as a stream, so a chunked
//! body is decoded once, and everything that a server controls is bounded: the head, the body, the
//! number of redirects and the time of the whole exchange (name lookup included). A caller sets
//! those limits in [`Limits`]; what a caller needs on top (its `User-Agent`, `SOAPACTION`, an error
//! type of its own) stays with the caller.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Longest chunk-size line (hex digits and extensions) accepted.
const MAX_CHUNK_LINE: usize = 1024;

/// What can go wrong with one exchange.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpError {
    /// The deadline of the exchange ran out.
    Timeout,
    /// The socket failed (connect, read, write).
    Io(String),
    /// The server did not speak HTTP the way it must, or went over a limit.
    Protocol(String),
    /// The address cannot be used (the text is the address).
    InvalidUrl(String),
}

impl From<std::io::Error> for HttpError {
    fn from(e: std::io::Error) -> Self {
        if crate::common::util::is_timeout(e.kind()) {
            HttpError::Timeout
        } else {
            HttpError::Io(e.to_string())
        }
    }
}

/// What a caller allows one exchange to cost.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// The whole exchange, the name lookup included, must end within this time.
    pub timeout: Duration,
    /// The longest connection attempt to one address (several addresses may be tried).
    pub connect_cap: Duration,
    /// Bytes of the status line and headers together.
    pub max_head: usize,
    /// Bytes of the body, after the chunked framing is removed.
    pub max_body: usize,
    /// Redirects followed (GET only, to the same host and port over plain HTTP). With 0 a redirect
    /// is returned as the answer it is.
    pub max_redirects: usize,
    /// Put up with devices that answer sloppily: a body that ends before its `Content-Length` is
    /// returned as it came, and a `Content-Length` that is not a number means "until the connection
    /// closes". The limits still apply. Off for servers that must be exact.
    pub lenient: bool,
}

impl Limits {
    /// No redirects, a 64 KiB head and a 16 MiB body, within `timeout`.
    pub fn new(timeout: Duration) -> Self {
        Self {
            timeout,
            connect_cap: Duration::from_secs(5),
            max_head: 64 * 1024,
            max_body: 16 * 1024 * 1024,
            max_redirects: 0,
            lenient: false,
        }
    }
}

/// An HTTP answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    /// Header names are lowercased.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    /// A header value, the name compared without regard to case.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// The body as text (invalid UTF-8 is replaced).
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// An address split into the parts a transport needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Url {
    pub https: bool,
    /// Without the brackets of an IPv6 address.
    pub host: String,
    pub port: u16,
    /// Path and query, always starting with `/`. No fragment.
    pub path: String,
}

impl Url {
    /// The `Host` header: the port is left out when it is the default of the scheme.
    pub fn host_header(&self) -> String {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        if self.port == if self.https { 443 } else { 80 } {
            host
        } else {
            format!("{host}:{}", self.port)
        }
    }
}

/// Parses `http://host[:port][/path]` and `https://...` (the scheme in any case, IPv6 hosts in
/// brackets). Refused: any other scheme, user name and password in front of the host, port 0, an
/// empty host, and any space or control character (which would split the request).
pub fn parse_url(url: &str) -> Option<Url> {
    let url = url.trim();
    if url.bytes().any(|b| b <= b' ' || b == 0x7f) {
        return None;
    }
    let (scheme, rest) = url.split_once("://")?;
    let https = if scheme.eq_ignore_ascii_case("https") {
        true
    } else if scheme.eq_ignore_ascii_case("http") {
        false
    } else {
        return None;
    };
    let rest = rest.split('#').next().unwrap_or("");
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
        let port = if after.is_empty() {
            default_port
        } else {
            port_number(after.strip_prefix(':')?)?
        };
        (host, port)
    } else if let Some((host, port)) = authority.rsplit_once(':') {
        (host, port_number(port)?)
    } else {
        (authority, default_port)
    };
    (!host.is_empty() && port != 0).then(|| Url {
        https,
        host: host.to_string(),
        port,
        path,
    })
}

/// A port written with digits only (no sign), in 1..=65535 (0 is refused by the caller).
fn port_number(text: &str) -> Option<u16> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

#[derive(Clone, Copy)]
struct Deadline(Instant);

impl Deadline {
    fn left(self) -> Result<Duration, HttpError> {
        let left = self.0.saturating_duration_since(Instant::now());
        if left.is_zero() {
            Err(HttpError::Timeout)
        } else {
            Ok(left)
        }
    }
}

/// A stream whose every read and write is limited by the deadline of the exchange.
struct Limited {
    stream: TcpStream,
    deadline: Deadline,
}

impl Read for Limited {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self
            .deadline
            .left()
            .map_err(|_| std::io::ErrorKind::TimedOut)?;
        self.stream.set_read_timeout(Some(left))?;
        self.stream.read(buf)
    }
}

impl Write for Limited {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let left = self
            .deadline
            .left()
            .map_err(|_| std::io::ErrorKind::TimedOut)?;
        self.stream.set_write_timeout(Some(left))?;
        self.stream.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.stream.flush()
    }
}

/// The addresses of `host`. A name is looked up on its own thread, so that a resolver that hangs
/// ends the exchange at its deadline (the thread ends when the lookup does).
fn resolve(host: &str, port: u16, deadline: Deadline) -> Result<Vec<SocketAddr>, HttpError> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(vec![SocketAddr::new(ip, port)]);
    }
    let (tx, rx) = mpsc::channel();
    let name = host.to_string();
    std::thread::Builder::new()
        .name("lanterna-dns".into())
        .spawn(move || {
            let _ = tx.send(
                (name.as_str(), port)
                    .to_socket_addrs()
                    .map(Iterator::collect::<Vec<_>>),
            );
        })
        .map_err(|e| HttpError::Io(e.to_string()))?;
    match rx.recv_timeout(deadline.left()?) {
        Ok(Ok(addrs)) if !addrs.is_empty() => Ok(addrs),
        Ok(Ok(_)) => Err(HttpError::Io(format!("cannot resolve {host}"))),
        Ok(Err(e)) => Err(HttpError::Io(format!("cannot resolve {host}: {e}"))),
        Err(_) => Err(HttpError::Timeout),
    }
}

fn connect(url: &Url, limits: &Limits, deadline: Deadline) -> Result<TcpStream, HttpError> {
    let mut last = HttpError::Io(format!("cannot resolve {}", url.host));
    for addr in resolve(&url.host, url.port, deadline)? {
        let left = deadline.left()?;
        match TcpStream::connect_timeout(&addr, left.min(limits.connect_cap)) {
            Ok(stream) => return Ok(stream),
            Err(e) => {
                last = match HttpError::from(e) {
                    HttpError::Io(m) => {
                        HttpError::Io(format!("cannot connect to {}:{}: {m}", url.host, url.port))
                    }
                    other => other,
                };
            }
        }
    }
    Err(last)
}

/// One request and its answer. `headers` come after `Host` and `Connection: close`; a
/// `Content-Length` is added for any method but GET and HEAD, or when there is a body.
pub fn request(
    method: &str,
    url: &Url,
    headers: &[(&str, &str)],
    body: &[u8],
    limits: &Limits,
) -> Result<Response, HttpError> {
    let deadline = Deadline(Instant::now() + limits.timeout);
    let mut current = url.clone();
    for _ in 0..=limits.max_redirects {
        let response = exchange(method, &current, headers, body, limits, deadline)?;
        let redirect = matches!(response.status, 301 | 302 | 303 | 307 | 308);
        if !redirect || limits.max_redirects == 0 || method != "GET" {
            return Ok(response);
        }
        let location = response
            .header("location")
            .ok_or_else(|| HttpError::Protocol("redirect without a location".into()))?;
        current = redirect_target(&current, location)?;
    }
    Err(HttpError::Protocol("too many redirects".into()))
}

/// Where a redirect from `current` leads: only the same host and port, over plain HTTP.
fn redirect_target(current: &Url, location: &str) -> Result<Url, HttpError> {
    if location.starts_with('/') && !location.starts_with("//") {
        let next = parse_url(&format!(
            "http://{}{location}",
            current.host_header_with_port()
        ));
        return next.ok_or_else(|| HttpError::Protocol("bad redirect location".into()));
    }
    let next =
        parse_url(location).ok_or_else(|| HttpError::Protocol("bad redirect location".into()))?;
    if next.https || !next.host.eq_ignore_ascii_case(&current.host) || next.port != current.port {
        return Err(HttpError::Protocol(
            "redirect to another host or to https".into(),
        ));
    }
    Ok(next)
}

impl Url {
    /// `host:port`, with the brackets of an IPv6 host.
    fn host_header_with_port(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
}

/// Nothing that goes into the request head may carry a line break or another control character:
/// it would end the line and add headers or a second request.
fn check_request_text(method: &str, url: &Url, headers: &[(&str, &str)]) -> Result<(), HttpError> {
    let clean = |t: &str| !t.bytes().any(|b| b < b' ' && b != b'\t' || b == 0x7f);
    if method.is_empty() || !method.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err(HttpError::Protocol(format!("bad method: {method}")));
    }
    if !url.path.starts_with('/')
        || url.path.bytes().any(|b| b <= b' ' || b == 0x7f)
        || url.host.bytes().any(|b| b <= b' ' || b == 0x7f)
    {
        return Err(HttpError::InvalidUrl(url.host.clone()));
    }
    for (k, v) in headers {
        let name_ok = !k.is_empty() && k.bytes().all(|b| b.is_ascii_graphic() && b != b':');
        if !name_ok || !clean(v) {
            return Err(HttpError::Protocol(format!("bad header: {k}")));
        }
    }
    Ok(())
}

fn exchange(
    method: &str,
    url: &Url,
    headers: &[(&str, &str)],
    body: &[u8],
    limits: &Limits,
    deadline: Deadline,
) -> Result<Response, HttpError> {
    if url.https {
        return Err(HttpError::InvalidUrl(format!(
            "https is not supported: {}",
            url.host
        )));
    }
    check_request_text(method, url, headers)?;
    let stream = connect(url, limits, deadline)?;
    let _ = stream.set_nodelay(true);
    let mut head = format!(
        "{method} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n",
        url.path,
        url.host_header()
    );
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    if !matches!(method, "GET" | "HEAD") || !body.is_empty() {
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    let mut stream = Limited { stream, deadline };
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()?;
    read_response(&mut BufReader::new(stream), limits, method == "HEAD")
}

/// Reads up to and including `\n`, failing when the line is longer than `budget` bytes.
fn read_line_limited<R: BufRead>(reader: &mut R, budget: &mut usize) -> Result<Vec<u8>, HttpError> {
    let mut line = Vec::new();
    let n = reader
        .by_ref()
        .take(*budget as u64 + 1)
        .read_until(b'\n', &mut line)?;
    if n > *budget {
        return Err(HttpError::Protocol("header too large".into()));
    }
    if n == 0 || line.last() != Some(&b'\n') {
        return Err(HttpError::Protocol("connection closed early".into()));
    }
    *budget -= n;
    while matches!(line.last(), Some(b'\n' | b'\r')) {
        line.pop();
    }
    Ok(line)
}

/// Appends exactly `len` bytes of `reader` to `out`, never growing `out` past `max`. The room is
/// taken as the bytes arrive, not at once, so a server cannot make this allocate what it does not send.
fn read_exact_capped<R: Read>(
    reader: &mut R,
    out: &mut Vec<u8>,
    len: u64,
    max: usize,
) -> Result<(), HttpError> {
    if len > max.saturating_sub(out.len()) as u64 {
        return Err(HttpError::Protocol("body too large".into()));
    }
    let got = reader.by_ref().take(len).read_to_end(out)? as u64;
    if got < len {
        return Err(HttpError::Protocol("connection closed early".into()));
    }
    Ok(())
}

/// Digits only (no sign, no space) as a number, or `None`.
fn digits(text: &str, radix: u32) -> Option<u64> {
    if text.is_empty() || text.len() > 20 || !text.chars().all(|c| c.is_digit(radix)) {
        return None;
    }
    u64::from_str_radix(text, radix).ok()
}

/// Reads one answer: status line, headers, then the body framed by `Transfer-Encoding: chunked`,
/// by `Content-Length`, or by the end of the connection. `head_only` is a `HEAD` request.
fn read_response<R: BufRead>(
    reader: &mut R,
    limits: &Limits,
    head_only: bool,
) -> Result<Response, HttpError> {
    let mut budget = limits.max_head;
    let status_line =
        String::from_utf8_lossy(&read_line_limited(reader, &mut budget)?).into_owned();
    let mut parts = status_line.split_whitespace();
    let status = match (
        parts.next(),
        parts.next().and_then(|c| c.parse::<u16>().ok()),
    ) {
        (Some(v), Some(code)) if v.starts_with("HTTP/1.") => code,
        _ => {
            return Err(HttpError::Protocol(format!(
                "bad status line: {status_line}"
            )));
        }
    };
    let mut headers: Vec<(String, String)> = Vec::new();
    loop {
        let line = read_line_limited(reader, &mut budget)?;
        if line.is_empty() {
            break;
        }
        let line = String::from_utf8_lossy(&line).into_owned();
        if line.starts_with([' ', '\t']) {
            // A folded line goes on with the value of the header before it.
            if let Some((_, value)) = headers.last_mut() {
                value.push(' ');
                value.push_str(line.trim());
            }
        } else if let Some((k, v)) = line.split_once(':') {
            headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
        }
    }
    let mut response = Response {
        status,
        headers,
        body: Vec::new(),
    };
    let max = limits.max_body;
    if head_only || status == 204 || status == 304 || (100..200).contains(&status) {
        return Ok(response);
    }
    let chunked = response
        .header("transfer-encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));
    let lengths: Vec<&str> = response
        .headers
        .iter()
        .filter(|(k, _)| k == "content-length")
        .map(|(_, v)| v.as_str())
        .collect();
    let mut body = Vec::new();
    let length = lengths.first().map(|first| {
        digits(first, 10)
            .filter(|_| lengths.iter().all(|l| l == first))
            .ok_or_else(|| HttpError::Protocol(format!("bad content-length: {first}")))
    });
    if chunked {
        read_chunked(reader, &mut body, max)?;
    } else if let Some(Ok(len)) = &length {
        match read_exact_capped(reader, &mut body, *len, max) {
            // A short body is what the device sent when it is lenient.
            Err(HttpError::Protocol(m)) if limits.lenient && m == "connection closed early" => {}
            other => other?,
        }
    } else if let Some(Err(e)) = length.filter(|_| !limits.lenient) {
        return Err(e);
    } else {
        reader
            .by_ref()
            .take(max as u64 + 1)
            .read_to_end(&mut body)?;
        if body.len() > max {
            return Err(HttpError::Protocol("body too large".into()));
        }
    }
    response.body = body;
    Ok(response)
}

/// Decodes a chunked body into `out` as it arrives, trailers included. A size that is not hex
/// digits, a chunk that is cut off or has no `CRLF` after it, and a body over `max` are errors.
fn read_chunked<R: BufRead>(
    reader: &mut R,
    out: &mut Vec<u8>,
    max: usize,
) -> Result<(), HttpError> {
    loop {
        let mut budget = MAX_CHUNK_LINE;
        let line = String::from_utf8_lossy(&read_line_limited(reader, &mut budget)?).into_owned();
        let size_text = line.split(';').next().unwrap_or("").trim();
        let size = digits(size_text, 16)
            .ok_or_else(|| HttpError::Protocol(format!("bad chunk size: {size_text}")))?;
        if size == 0 {
            // Trailers, up to the blank line.
            let mut budget = MAX_CHUNK_LINE * 16;
            while !read_line_limited(reader, &mut budget)?.is_empty() {}
            return Ok(());
        }
        read_exact_capped(reader, out, size, max)?;
        let mut budget = 8;
        if !read_line_limited(reader, &mut budget)?.is_empty() {
            return Err(HttpError::Protocol("bad chunk end".into()));
        }
    }
}

#[cfg(test)]
mod tests;
