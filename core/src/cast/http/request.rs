//! One request: parse, route and serve a file or a live stream.

use super::*;

pub(super) struct Request {
    pub method: String,
    pub path: String,
    range: Option<String>,
    headers: String,
    body_prefix: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> io::Result<Option<&str>> {
        let mut values = self.headers.lines().filter_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.trim().eq_ignore_ascii_case(name).then(|| value.trim())
        });
        let first = values.next();
        if values.next().is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "duplicate header",
            ));
        }
        Ok(first)
    }

    pub fn read_body(&self, stream: &mut TcpStream, max: usize) -> io::Result<Vec<u8>> {
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid body framing");
        let len = self
            .header("Content-Length")?
            .and_then(|len| len.parse().ok())
            .filter(|&len| len <= max && len >= self.body_prefix.len())
            .ok_or_else(invalid)?;
        if self.header("Transfer-Encoding")?.is_some() {
            return Err(invalid());
        }
        let mut body = self.body_prefix.clone();
        body.resize(len, 0);
        let deadline = Instant::now() + remote::REQUEST_TIMEOUT;
        let mut read = self.body_prefix.len();
        while read < len {
            set_read_deadline(stream, deadline)?;
            let count = stream.read(&mut body[read..])?;
            if count == 0 {
                return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
            }
            read += count;
        }
        Ok(body)
    }
}

fn set_read_deadline(stream: &TcpStream, deadline: Instant) -> io::Result<()> {
    let remaining = deadline
        .checked_duration_since(Instant::now())
        .ok_or_else(|| io::Error::from(io::ErrorKind::TimedOut))?;
    stream.set_read_timeout(Some(remaining.max(Duration::from_millis(1))))
}

fn read_request(stream: &mut TcpStream, timeout: Duration) -> io::Result<Request> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    let deadline = Instant::now() + timeout;
    let end = loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
            && pos <= MAX_REQUEST_HEAD
        {
            break pos;
        }
        if buf.len() > MAX_REQUEST_HEAD {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "request head too large",
            ));
        }
        set_read_deadline(stream, deadline)?;
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "closed before the request",
            ));
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let text = String::from_utf8_lossy(&buf[..end]);
    let headers = text.split_once("\r\n").map_or("", |(_, headers)| headers);
    let mut lines = text.split("\r\n");
    let mut first = lines.next().unwrap_or("").split_whitespace();
    let (Some(method), Some(target)) = (first.next(), first.next()) else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "bad request line",
        ));
    };
    let path = target.split('?').next().unwrap_or("").to_string();
    let mut range = None;
    for l in lines {
        if let Some((k, v)) = l.split_once(':')
            && k.trim().eq_ignore_ascii_case("range")
        {
            range = Some(v.trim().to_string());
        }
    }
    Ok(Request {
        method: method.to_string(),
        path,
        range,
        headers: headers.to_string(),
        body_prefix: buf[end + 4..].to_vec(),
    })
}

/// What happened on a connection, for the log line.
struct Outcome {
    status: u16,
    bytes: u64,
}

pub(super) fn handle_connection(
    inner: &Arc<Inner>,
    conn: server::Connection,
    mut stream: TcpStream,
) {
    let peer = conn.peer;
    let started = Instant::now();
    let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
    let timeout = if conn.cast_peer {
        REQUEST_TIMEOUT
    } else {
        remote::REQUEST_TIMEOUT
    };
    let req = match read_request(&mut stream, timeout) {
        Ok(r) => r,
        Err(e) => {
            log::debug!("cast http {}: no valid request: {e}", peer.ip());
            refuse(stream, 400);
            return;
        }
    };
    if req.path.starts_with("/r/") || !conn.cast_peer {
        remote::route(inner, &conn, stream, &req);
        return;
    }
    inner.requests.fetch_add(1, Ordering::SeqCst);
    let (out, shown) = route(inner, conn.id, &mut stream, &req);
    log::info!(
        "cast http {} {} {} range={} -> {} {}B {}ms",
        peer.ip(),
        req.method,
        shown,
        req.range.as_deref().unwrap_or("-"),
        out.status,
        out.bytes,
        started.elapsed().as_millis()
    );
    let _ = stream.shutdown(Shutdown::Both);
}

fn simple(stream: &mut TcpStream, status: u16, extra: &[(&str, String)]) -> Outcome {
    let mut h: Vec<(&str, String)> = vec![("Content-Length", "0".into())];
    h.extend_from_slice(extra);
    let _ = stream.write_all(&build_head(status, &h));
    Outcome { status, bytes: 0 }
}

/// Returns the outcome and the path to show in the log (token removed).
fn route(inner: &Arc<Inner>, id: u64, stream: &mut TcpStream, req: &Request) -> (Outcome, String) {
    let head_only = match req.method.as_str() {
        "GET" => false,
        "HEAD" => true,
        _ => {
            return (
                simple(stream, 405, &[("Allow", "GET, HEAD".into())]),
                "-".into(),
            );
        }
    };
    let trimmed = req.path.trim_start_matches('/');
    let Some((token, rest)) = trimmed.split_once('/') else {
        return (simple(stream, 404, &[]), "-".into());
    };
    if token != inner.token {
        return (simple(stream, 404, &[]), "-".into());
    }
    let full = format!("{token}/{rest}");
    let (media, sub, cover) = {
        let st = lock(&inner.state);
        (st.media.clone(), st.sub.clone(), st.cover.clone())
    };
    if let Some(m) = media.filter(|m| m.rel == full) {
        // Register the stream so a replacement can close it; refuse if already replaced.
        if let Some(entry) = lock(&inner.conns).get_mut(&id) {
            entry.1 = Some(m.cancel.clone());
        }
        if m.cancel.load(Ordering::SeqCst) {
            return (simple(stream, 404, &[]), rest.to_string());
        }
        let out = match &m.kind {
            MediaKind::File(path) => serve_file(stream, &m, path, head_only, req.range.as_deref()),
            MediaKind::Live {
                source,
                est_len,
                duration,
                features,
            } => serve_live(
                (inner, id),
                stream,
                &m,
                source,
                (*est_len, *duration, features),
                head_only,
                req.range.as_deref(),
            ),
        };
        return (out, rest.to_string());
    }
    for blob in [sub, cover].into_iter().flatten() {
        if blob.rel == full {
            let h = [
                ("Content-Type", blob.mime.clone()),
                ("Content-Length", blob.bytes.len().to_string()),
            ];
            let _ = stream.write_all(&build_head(200, &h));
            let mut sent = 0;
            if !head_only && stream.write_all(&blob.bytes).is_ok() {
                sent = blob.bytes.len() as u64;
            }
            return (
                Outcome {
                    status: 200,
                    bytes: sent,
                },
                rest.to_string(),
            );
        }
    }
    (simple(stream, 404, &[]), rest.to_string())
}

fn media_headers(
    m: &Media,
    features: &str,
    len: u64,
    content_range: Option<String>,
) -> Vec<(&'static str, String)> {
    let mut h = vec![
        ("Content-Type", m.mime.clone()),
        ("Accept-Ranges", "bytes".into()),
        ("Content-Length", len.to_string()),
        ("transferMode.dlna.org", "Streaming".into()),
        ("contentFeatures.dlna.org", features.into()),
    ];
    if let Some(cr) = content_range {
        h.push(("Content-Range", cr));
    }
    if let Some(c) = &m.caption {
        h.push(("CaptionInfo.sec", c.clone()));
    }
    h
}

fn is_disconnect(e: &io::Error) -> bool {
    use io::ErrorKind::*;
    matches!(
        e.kind(),
        BrokenPipe
            | ConnectionReset
            | ConnectionAborted
            | TimedOut
            | WouldBlock
            | NotConnected
            | UnexpectedEof
    )
}

/// Writes all of `data`. A write that times out (the TV stopped reading, for example paused) is
/// tried again until `stall_limit` passes without a single byte going out or the media is cancelled
/// (cancel also shuts the socket down, which ends a blocked write).
pub(super) fn write_patiently<W: Write>(
    out: &mut W,
    mut data: &[u8],
    cancel: &AtomicBool,
    stall_limit: Duration,
) -> io::Result<()> {
    let mut stalled_since: Option<Instant> = None;
    while !data.is_empty() {
        match out.write(data) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => {
                data = &data[n..];
                stalled_since = None;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                if cancel.load(Ordering::SeqCst) {
                    return Err(e);
                }
                if stalled_since.get_or_insert_with(Instant::now).elapsed() >= stall_limit {
                    return Err(e);
                }
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Copies at most `len` bytes; returns the bytes sent. A client disconnect is normal (debug log).
fn copy_body(out: &mut TcpStream, reader: &mut dyn Read, len: u64, cancel: &AtomicBool) -> u64 {
    let mut buf = vec![0u8; BUF_SIZE];
    let mut sent = 0u64;
    while sent < len && !cancel.load(Ordering::SeqCst) {
        let want = ((len - sent) as usize).min(BUF_SIZE);
        let n = match reader.read(&mut buf[..want]) {
            Ok(0) => break, // the source ended early: just close
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => {
                log::warn!("cast http: source read failed: {e}");
                break;
            }
        };
        if let Err(e) = write_patiently(out, &buf[..n], cancel, WRITE_STALL_LIMIT) {
            if is_disconnect(&e) {
                log::debug!("cast http: client disconnected: {e}");
            } else {
                log::warn!("cast http: write failed: {e}");
            }
            break;
        }
        sent += n as u64;
    }
    sent
}

fn serve_file(
    stream: &mut TcpStream,
    m: &Media,
    path: &Path,
    head_only: bool,
    range: Option<&str>,
) -> Outcome {
    let mut file = match File::open(path) {
        Ok(f) => f,
        Err(e) => {
            log::warn!("cast http: cannot open {}: {e}", path.display());
            return simple(stream, 404, &[]);
        }
    };
    let total = match file.metadata() {
        Ok(md) => md.len(),
        Err(_) => return simple(stream, 500, &[]),
    };
    let (status, first, len, cr) = match range.and_then(parse_range) {
        None => (200, 0, total, None),
        Some(spec) => match resolve_range(spec, total) {
            Some((a, b)) => (206, a, b - a + 1, Some(format!("bytes {a}-{b}/{total}"))),
            None => {
                return simple(
                    stream,
                    416,
                    &[("Content-Range", format!("bytes */{total}"))],
                );
            }
        },
    };
    if stream
        .write_all(&build_head(
            status,
            &media_headers(m, FEATURES_FILE, len, cr),
        ))
        .is_err()
    {
        return Outcome { status, bytes: 0 };
    }
    if head_only || len == 0 || file.seek(SeekFrom::Start(first)).is_err() {
        return Outcome { status, bytes: 0 };
    }
    let bytes = copy_body(stream, &mut file, len, &m.cancel);
    Outcome { status, bytes }
}

/// Watches a connection for up to `grace`: true when the peer closed it (or it broke), false when it is
/// still open at the end or the resource was cancelled. Nothing is read from it (a peeked byte stays).
fn peer_closes_within(stream: &mut TcpStream, grace: Duration, cancel: &AtomicBool) -> bool {
    let step = Duration::from_millis(25);
    let end = Instant::now() + grace;
    let _ = stream.set_read_timeout(Some(step));
    let mut probe = [0u8; 1];
    let closed = loop {
        match stream.peek(&mut probe) {
            Ok(0) => break true,
            Ok(_) => break false, // more data from the TV (pipelined request): not a close
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) => {}
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => break true,
        }
        if cancel.load(Ordering::SeqCst) || Instant::now() >= end {
            break false;
        }
    };
    let _ = stream.set_read_timeout(Some(REQUEST_TIMEOUT));
    closed
}

fn serve_live(
    (inner, id): (&Arc<Inner>, u64),
    stream: &mut TcpStream,
    m: &Media,
    source: &Arc<dyn LiveSource>,
    (est_len, duration, features): (u64, f64, &'static str),
    head_only: bool,
    range: Option<&str>,
) -> Outcome {
    let Some((start, partial)) = live_start(range.and_then(parse_range), est_len) else {
        return simple(
            stream,
            416,
            &[("Content-Range", format!("bytes */{est_len}"))],
        );
    };
    let len = est_len - start;
    let (status, cr) = if partial {
        (
            206,
            Some(format!("bytes {start}-{}/{est_len}", est_len - 1)),
        )
    } else {
        (200, None)
    };
    if stream
        .write_all(&build_head(status, &media_headers(m, features, len, cr)))
        .is_err()
    {
        return Outcome { status, bytes: 0 };
    }
    // Tail probe: the TV reads the very end of the file to find the duration/index. Answer with the
    // declared range headers but send nothing and do not start the producer.
    if head_only || len == 0 || is_tail_probe(start, est_len) {
        return Outcome { status, bytes: 0 };
    }
    // A seek hint belongs to the request it was made for. A request in the probe zone that is not near
    // the hinted position is not that seek (it is the TV's end probe): it must not take the hint.
    let probe_zone = is_probe_zone(start, est_len);
    let hint = {
        let mut st = lock(&inner.state);
        match st.hint {
            Some((t, at))
                if at.elapsed() < HINT_WINDOW
                    && (!probe_zone || hint_matches(t, duration, est_len, start)) =>
            {
                st.hint.take().map(|(t, at)| (t, at.elapsed()))
            }
            _ => None,
        }
    };
    if probe_zone && hint.is_none() {
        // Probably the end probe: the TV closes it within a moment, so do not start the producer yet.
        if peer_closes_within(stream, PROBE_GRACE, &m.cancel) {
            log::debug!(
                "cast http: end probe from byte {start} closed by the TV, producer not started"
            );
            return Outcome { status, bytes: 0 };
        }
    }
    let t = offset_to_time(duration, est_len, start, hint);
    // Only the newest request of the media encodes: the older ones are closed (their producers die).
    let _live = inner.begin_live(id);
    let mut reader = match source.open(t) {
        Ok(r) => r,
        Err(e) => {
            log::warn!("cast http: cannot open the live source at {t:.1}s: {e}");
            return Outcome { status, bytes: 0 };
        }
    };
    log::debug!("cast http: live stream from byte {start} = {t:.1}s");
    let bytes = copy_body(stream, reader.as_mut(), len, &m.cancel);
    drop(reader); // kills the producer
    Outcome { status, bytes }
}
