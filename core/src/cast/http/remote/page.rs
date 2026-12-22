use super::*;
use crate::cast::http::request::Request;
use crate::cast::http::server::{Connection, Inner};

const HTML: &[u8] = include_bytes!("index.html");
pub(super) const CSS: &str = include_str!("remote.css");
const JS: &[u8] = include_bytes!("remote.js");
const POLICY: &str =
    "default-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'";

fn head(status: u16, kind: &str, len: Option<usize>) -> Vec<u8> {
    let mut headers = vec![
        ("Content-Type", kind.into()),
        ("Cache-Control", "no-store".into()),
        ("Referrer-Policy", "no-referrer".into()),
        ("X-Content-Type-Options", "nosniff".into()),
        ("Content-Security-Policy", POLICY.into()),
    ];
    if let Some(len) = len
        && status != 204
    {
        headers.push(("Content-Length", len.to_string()));
    }
    if status == 405 {
        headers.push(("Allow", "POST".into()));
    }
    build_head(status, &headers)
}

fn respond(stream: &mut TcpStream, status: u16, kind: &str, body: &[u8]) -> io::Result<()> {
    stream.write_all(&head(status, kind, Some(body.len())))?;
    stream.write_all(body)
}

pub(super) fn route(inner: &Arc<Inner>, conn: &Connection, mut stream: TcpStream, req: &Request) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
    let Some(remote) = &conn.remote else {
        return refuse(stream, 404);
    };
    if let Some(entry) = lock(&inner.conns).get_mut(&conn.id) {
        entry.1 = Some(Arc::clone(&remote.cancel));
    }
    if remote.cancel.load(Ordering::SeqCst) {
        return;
    }
    let Ok(local) = stream.local_addr() else {
        return;
    };
    let host = local.to_string();
    if !matches!(req.header("Host"), Ok(Some(value)) if value == host)
        || !req.header("Origin").is_ok_and(|origin| {
            origin.is_none_or(|value| value.strip_prefix("http://") == Some(host.as_str()))
        })
    {
        return refuse(stream, 403);
    }
    let resource = match remote.authenticate(&req.path, conn.peer.ip()) {
        Ok(resource) => resource,
        Err(status) => return refuse(stream, status),
    };
    let _ = match (req.method.as_str(), resource) {
        ("GET", "") => respond(&mut stream, 200, "text/html; charset=utf-8", HTML),
        ("GET", "remote.css") => respond(&mut stream, 200, "text/css", remote.styles.as_bytes()),
        ("GET", "remote.js") => respond(&mut stream, 200, "text/javascript", JS),
        ("GET", "config") => respond(&mut stream, 200, "application/json", &remote.config),
        ("GET", "events") => events(&mut stream, remote, conn),
        ("GET", path) if path.starts_with("thumbnail/") => {
            let revision = path["thumbnail/".len()..].parse().ok();
            let thumbnail = {
                let view = lock(&remote.view);
                (Some(view.media_revision) == revision)
                    .then(|| view.thumbnail.clone())
                    .flatten()
            };
            match thumbnail {
                Some(image) => respond(&mut stream, 200, image.mime, &image.bytes),
                None => return refuse(stream, 404),
            }
        }
        ("POST", "command") => {
            let status = command(&mut stream, remote, req);
            if status != 204 {
                return refuse(stream, status);
            }
            respond(&mut stream, status, "text/plain", &[])
        }
        (_, "command") => respond(&mut stream, 405, "text/plain", &[]),
        _ => return refuse(stream, 404),
    };
    let _ = stream.shutdown(Shutdown::Both);
}

fn command(stream: &mut TcpStream, remote: &Session, req: &Request) -> u16 {
    if !matches!(req.header("Content-Type"), Ok(Some("application/json"))) {
        return 415;
    }
    let Some((cmd, file)) = req
        .read_body(stream, 512)
        .ok()
        .and_then(|body| parse_command(&body))
        .filter(|(cmd, _)| cmd.valid())
    else {
        return 400;
    };
    if remote.enqueue(cmd, file) { 204 } else { 503 }
}

/// A command and, when the page names it in `file`, the file it showed when the command was made.
pub(super) fn parse_command(body: &[u8]) -> Option<(RemoteCommand, Option<u64>)> {
    let mut value: serde_json::Value = serde_json::from_slice(body).ok()?;
    let file = match value.as_object_mut()?.remove("file") {
        None | Some(serde_json::Value::Null) => None,
        Some(file) => Some(file.as_u64()?),
    };
    Some((serde_json::from_value(value).ok()?, file))
}

struct Client<'a> {
    remote: &'a Session,
    id: u64,
}

impl Drop for Client<'_> {
    fn drop(&mut self) {
        lock(&self.remote.clients).remove(&self.id);
        self.remote.notify_clients();
    }
}

fn events(stream: &mut TcpStream, remote: &Session, conn: &Connection) -> io::Result<()> {
    {
        let mut clients = lock(&remote.clients);
        if clients.len() == MAX_STREAMS {
            return respond(stream, 503, "text/plain", &[]);
        }
        clients.insert(conn.id, conn.peer.ip());
    }
    remote.notify_clients();
    let _client = Client {
        remote,
        id: conn.id,
    };
    stream.write_all(&head(200, "text/event-stream; charset=utf-8", None))?;
    let mut seen = 0;
    loop {
        let view = lock(&remote.view);
        let (view, _) = remote
            .changed
            .wait_timeout_while(view, HEARTBEAT, |view| {
                view.revision == seen && !remote.cancel.load(Ordering::SeqCst)
            })
            .unwrap_or_else(|e| e.into_inner());
        if remote.cancel.load(Ordering::SeqCst) {
            return Ok(());
        }
        let event = (seen != view.revision).then(|| Arc::clone(&view.event));
        seen = view.revision;
        drop(view);
        stream.write_all(event.as_deref().map_or(b": heartbeat\n\n", Vec::as_slice))?;
    }
}
