//! The HTTP side of the speech engines: requests to servers on this PC only (`whisper-server`,
//! `llama-server`), over the shared client in `common::http` with this module's limits (a 16 KiB
//! head, a 64 MiB body, one deadline for the whole exchange). No TLS.

use std::net::Ipv4Addr;
use std::time::Duration;

use super::SpeechError;
use crate::common::http::{self, HttpError, Limits};

pub use crate::common::http::{Response as HttpResponse, parse_url};

pub const MAX_HEADER_BYTES: usize = 16 * 1024;
pub const MAX_BODY_BYTES: usize = 64 * 1024 * 1024;

impl From<HttpError> for SpeechError {
    fn from(e: HttpError) -> Self {
        match e {
            HttpError::Timeout => SpeechError::Timeout,
            HttpError::Io(m) => SpeechError::Io(m),
            HttpError::Protocol(m) => SpeechError::Http(m),
            HttpError::InvalidUrl(u) => SpeechError::Unsupported(u),
        }
    }
}

impl HttpResponse {
    /// The body as text, cut to `max` characters, for error messages.
    pub fn body_excerpt(&self, max: usize) -> String {
        String::from_utf8_lossy(&self.body)
            .chars()
            .take(max)
            .collect()
    }

    /// Turns a non-2xx answer into an error.
    pub fn error_for_status(self) -> Result<Self, SpeechError> {
        if self.is_success() {
            Ok(self)
        } else {
            Err(SpeechError::Status {
                code: self.status,
                body: self.body_excerpt(300),
            })
        }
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
        Self {
            name,
            filename: None,
            content_type: None,
            data: value.as_bytes(),
        }
    }
}

/// Builds a multipart/form-data body; the boundary must not occur in the data.
pub fn build_multipart(boundary: &str, fields: &[Field]) -> Vec<u8> {
    let mut out = Vec::new();
    for f in fields {
        out.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"",
                f.name
            )
            .as_bytes(),
        );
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

/// One request to `127.0.0.1:<port>`; the whole exchange must finish within `timeout`.
fn request(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
    timeout: Duration,
) -> Result<HttpResponse, SpeechError> {
    let url = http::Url {
        https: false,
        host: Ipv4Addr::LOCALHOST.to_string(),
        port,
        path: path.to_string(),
    };
    let mut limits = Limits::new(timeout);
    limits.max_head = MAX_HEADER_BYTES;
    limits.max_body = MAX_BODY_BYTES;
    let mut all = vec![("Accept", "*/*")];
    all.extend_from_slice(headers);
    Ok(http::request(method, &url, &all, body, &limits)?)
}

/// `GET path`.
pub fn http_get(
    port: u16,
    path: &str,
    headers: &[(&str, &str)],
    timeout: Duration,
) -> Result<HttpResponse, SpeechError> {
    request(port, "GET", path, headers, &[], timeout)
}

/// `POST path` with a JSON body.
pub fn http_post_json(
    port: u16,
    path: &str,
    headers: &[(&str, &str)],
    json: &[u8],
    timeout: Duration,
) -> Result<HttpResponse, SpeechError> {
    let mut all = vec![("Content-Type", "application/json")];
    all.extend_from_slice(headers);
    request(port, "POST", path, &all, json, timeout)
}

/// `POST path` with multipart/form-data.
pub fn http_post_multipart(
    port: u16,
    path: &str,
    headers: &[(&str, &str)],
    fields: &[Field],
    timeout: Duration,
) -> Result<HttpResponse, SpeechError> {
    let boundary = format!("----lanterna{:016x}", super::boundary_seed());
    let body = build_multipart(&boundary, fields);
    let content_type = format!("multipart/form-data; boundary={boundary}");
    let mut all = vec![("Content-Type", content_type.as_str())];
    all.extend_from_slice(headers);
    request(port, "POST", path, &all, &body, timeout)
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
    let prefix = if scheme.is_empty() {
        String::new()
    } else {
        format!("{scheme}://")
    };
    if path.is_empty() {
        format!("{prefix}{host}")
    } else {
        format!("{prefix}{host}/{path}")
    }
}

pub fn is_loopback_host(host: &str) -> bool {
    matches!(
        host.to_ascii_lowercase().as_str(),
        "127.0.0.1" | "localhost" | "::1"
    )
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
                    let len = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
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
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }
}

#[cfg(test)]
mod tests;
