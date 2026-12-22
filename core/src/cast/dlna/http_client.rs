//! HTTP for the DLNA control point: GET and POST to the TV or speaker on the local network, over
//! the shared client in `common::http`. No TLS, no redirects; the limits fit the odd devices that
//! answer with a long head or a body of tens of kilobytes.

use std::time::Duration;

use super::{DlnaError, Result};
use crate::common::http::{self, HttpError, Limits, Url};

pub use crate::common::http::Response as HttpResponse;

const USER_AGENT: (&str, &str) = ("User-Agent", "Lanterna UPnP/1.0");

impl From<HttpError> for DlnaError {
    fn from(e: HttpError) -> Self {
        match e {
            HttpError::Timeout => DlnaError::Timeout,
            HttpError::Io(m) => DlnaError::Io(m),
            HttpError::Protocol(m) => DlnaError::Parse(m),
            HttpError::InvalidUrl(u) => DlnaError::InvalidUrl(u),
        }
    }
}

/// Splits `http://host[:port][/path]`; an address with `https`, a user name or port 0 is refused.
pub fn parse_url(url: &str) -> Result<Url> {
    http::parse_url(url)
        .filter(|u| !u.https)
        .ok_or_else(|| DlnaError::InvalidUrl(url.to_string()))
}

/// GET `url`.
pub fn get(url: &str, timeout: Duration) -> Result<HttpResponse> {
    request("GET", url, &[], &[], timeout)
}

/// POST `body` to `url` with extra headers.
pub fn post(
    url: &str,
    headers: &[(&str, &str)],
    body: &[u8],
    timeout: Duration,
) -> Result<HttpResponse> {
    request("POST", url, headers, body, timeout)
}

fn request(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: &[u8],
    timeout: Duration,
) -> Result<HttpResponse> {
    let url = parse_url(url)?;
    let mut all = vec![USER_AGENT];
    all.extend_from_slice(headers);
    // Devices on the LAN answer sloppily: a short body or a broken length is put up with.
    let mut limits = Limits::new(timeout);
    limits.lenient = true;
    Ok(http::request(method, &url, &all, body, &limits)?)
}

#[cfg(test)]
mod tests;
