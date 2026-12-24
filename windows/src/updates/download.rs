//! WinHTTP downloads, shared by the automatic updates and the speech components. WinHTTP is the
//! transport of the pinned download that lives in core (`common::download`): the system proxy
//! and the certificate store keep working. The partial file, resume, size and SHA-256 rules are
//! core's; this file only fetches bytes.

use std::ffi::c_void;
use std::path::Path;
use std::sync::Arc;

pub use lanterna_core::common::download::{
    FetchError, decode_hex_32, remove_stale_parts, sha256_file,
};
use lanterna_core::common::download::{
    MAX_REDIRECTS, Sink, Transport, check_url, fetch_verified_with, redirect_target,
};
use lanterna_core::common::http::parse_url;

use windows::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_ADDREQ_FLAG_REPLACE,
    WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_OPTION_REDIRECT_POLICY,
    WINHTTP_OPTION_REDIRECT_POLICY_NEVER, WINHTTP_QUERY_CONTENT_LENGTH,
    WINHTTP_QUERY_CONTENT_RANGE, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_LOCATION,
    WINHTTP_QUERY_STATUS_CODE, WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect,
    WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption,
    WinHttpSetTimeouts,
};
use windows::core::{PCWSTR, w};

use crate::platform::util::wide;

pub use lanterna_kit::platform::hex::encode_hex;

/// Each connect, send and receive step may take this long: a connection that sends no byte for it
/// ends the call.
const HTTP_TIMEOUT_MS: i32 = 15_000;
/// The longest header value read, in bytes.
const MAX_HEADER_BYTES: usize = 64 * 1024;

struct WinHttpHandle(*mut c_void);

impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: closing a handle returned by WinHttpOpen/Connect/OpenRequest.
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

/// The value of a `Content-Length` header; a plain number of any size (a model of 5 GB does not fit the
/// 32 bits that WinHTTP's numeric query gives).
fn parse_content_length(value: &str) -> Option<u64> {
    value.trim().parse().ok()
}

/// The header `info` of a response as text, when it is there.
///
/// # Safety
/// `req` must be a valid WinHTTP request handle whose response was received.
unsafe fn query_header_text(req: *mut c_void, info: u32) -> Option<String> {
    // Signed addresses of release assets and model hosts run to a few hundred characters: ask for
    // the length first, then read into a buffer of that size.
    let mut len = 0u32;
    // SAFETY: a null buffer with a zero length only asks for the size (the caller vouches for `req`).
    let _ = unsafe {
        WinHttpQueryHeaders(
            req,
            info,
            PCWSTR::null(),
            None,
            &mut len,
            std::ptr::null_mut(),
        )
    };
    if len == 0 || len as usize > MAX_HEADER_BYTES {
        return None;
    }
    let mut buf = vec![0u16; (len as usize).div_ceil(2)];
    let mut len = (buf.len() * 2) as u32;
    // SAFETY: the buffer and its byte length are valid for the call.
    unsafe {
        WinHttpQueryHeaders(
            req,
            info,
            PCWSTR::null(),
            Some(buf.as_mut_ptr().cast::<c_void>()),
            &mut len,
            std::ptr::null_mut(),
        )
    }
    .ok()?;
    Some(String::from_utf16_lossy(
        &buf[..(len as usize / 2).min(buf.len())],
    ))
}

/// Starts the error of [`winhttp_get`] when the response ended before the announced length.
const TRUNCATED: &str = "truncated response";

/// What a callback of [`winhttp_get`] says: go on (`true`), stop without an error (`false`), or fail.
type Verdict = Result<bool, String>;

/// What [`winhttp_get`] tells about the answer: status, `Content-Range`, `Content-Length`.
type OnResponse<'a> = dyn FnMut(u16, Option<&str>, Option<u64>) -> Verdict + 'a;

/// GETs `url` through WinHTTP, with `Range: bytes=<range_from>-` when asked. Only `https` addresses
/// are fetched (plain `http` to this PC in debug builds), and every redirect is followed by hand
/// through the rule of core's download (`https` only), because WinHTTP's own policy would leave the
/// choice to the system. `on_response(status, content-range, content-length)` runs before the first
/// byte of the body and `on_data(block)` for each block.
fn winhttp_get(
    url: &str,
    version: &str,
    accept: Option<&str>,
    range_from: Option<u64>,
    on_response: &mut OnResponse,
    on_data: &mut dyn FnMut(&[u8]) -> Verdict,
) -> Result<(), String> {
    check_url(url)?;
    let mut current = url.to_string();
    for _ in 0..=MAX_REDIRECTS {
        match winhttp_once(&current, version, accept, range_from, on_response, on_data)? {
            None => return Ok(()),
            Some(location) => current = redirect_target(&current, &location)?,
        }
    }
    Err("too many redirects".into())
}

/// One request. `Some(location)` is a redirect to follow; nothing was reported to the callbacks.
fn winhttp_once(
    url: &str,
    version: &str,
    accept: Option<&str>,
    range_from: Option<u64>,
    on_response: &mut OnResponse,
    on_data: &mut dyn FnMut(&[u8]) -> Verdict,
) -> Result<Option<String>, String> {
    let parsed = parse_url(url).ok_or_else(|| format!("invalid URL: {url}"))?;
    let user_agent = wide(&format!("Lanterna/{version}"));
    // SAFETY: WinHTTP calls with NUL-terminated UTF-16 strings and handles guarded by RAII Drop.
    unsafe {
        let session = WinHttpOpen(
            PCWSTR(user_agent.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if session.is_null() {
            return Err(format!(
                "WinHttpOpen failed: {}",
                windows::core::Error::from_thread()
            ));
        }
        let session = WinHttpHandle(session);
        WinHttpSetTimeouts(
            session.0,
            HTTP_TIMEOUT_MS,
            HTTP_TIMEOUT_MS,
            HTTP_TIMEOUT_MS,
            HTTP_TIMEOUT_MS,
        )
        .map_err(|e| format!("WinHttpSetTimeouts failed: {e}"))?;
        // Redirects are followed by `winhttp_get`, under the rule of the download.
        WinHttpSetOption(
            Some(session.0),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes()),
        )
        .map_err(|e| format!("WinHttpSetOption failed: {e}"))?;

        let host_w = wide(&parsed.host);
        let connect = WinHttpConnect(session.0, PCWSTR(host_w.as_ptr()), parsed.port, 0);
        if connect.is_null() {
            return Err(format!(
                "WinHttpConnect failed: {}",
                windows::core::Error::from_thread()
            ));
        }
        let connect = WinHttpHandle(connect);

        let path_w = wide(&parsed.path);
        let flags = if parsed.https {
            WINHTTP_FLAG_SECURE
        } else {
            WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        let req = WinHttpOpenRequest(
            connect.0,
            w!("GET"),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        if req.is_null() {
            return Err(format!(
                "WinHttpOpenRequest failed: {}",
                windows::core::Error::from_thread()
            ));
        }
        let req = WinHttpHandle(req);

        for header in accept
            .map(|a| format!("Accept: {a}\r\n"))
            .into_iter()
            .chain(range_from.map(|from| format!("Range: bytes={from}-\r\n")))
        {
            let hdr_w = wide(&header);
            WinHttpAddRequestHeaders(
                req.0,
                &hdr_w[..hdr_w.len() - 1],
                WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
            )
            .map_err(|e| format!("WinHttpAddRequestHeaders failed: {e}"))?;
        }

        WinHttpSendRequest(req.0, None, None, 0, 0, 0)
            .map_err(|e| format!("WinHttpSendRequest failed: {e}"))?;
        WinHttpReceiveResponse(req.0, std::ptr::null_mut())
            .map_err(|e| format!("WinHttpReceiveResponse failed: {e}"))?;

        let mut status = 0u32;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut status).cast::<c_void>()),
            &mut status_len,
            std::ptr::null_mut(),
        )
        .map_err(|e| format!("WinHttpQueryHeaders(status) failed: {e}"))?;

        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            return query_header_text(req.0, WINHTTP_QUERY_LOCATION)
                .map(|l| Some(l.trim().to_string()))
                .ok_or_else(|| format!("status {status} without a location"));
        }

        // As text: the number form is 32 bits wide and a model file is larger than that.
        let content_len = query_header_text(req.0, WINHTTP_QUERY_CONTENT_LENGTH)
            .and_then(|v| parse_content_length(&v));
        let announced = content_len.filter(|&len| len != 0);
        let content_range = query_header_text(req.0, WINHTTP_QUERY_CONTENT_RANGE);
        if !on_response(status as u16, content_range.as_deref(), content_len)? {
            return Ok(None);
        }

        let mut total = 0u64;
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let mut avail = 0u32;
            WinHttpQueryDataAvailable(req.0, &mut avail)
                .map_err(|e| format!("WinHttpQueryDataAvailable failed: {e}"))?;
            if avail == 0 {
                break;
            }
            let mut remaining = avail as usize;
            while remaining > 0 {
                let to_read = remaining.min(buf.len());
                let mut read = 0u32;
                WinHttpReadData(
                    req.0,
                    buf.as_mut_ptr().cast::<c_void>(),
                    to_read as u32,
                    &mut read,
                )
                .map_err(|e| format!("WinHttpReadData failed: {e}"))?;
                if read == 0 {
                    break;
                }
                let n = read as usize;
                total = total.saturating_add(n as u64);
                if !on_data(&buf[..n])? {
                    return Ok(None);
                }
                remaining -= n;
            }
        }
        // The connection ended before everything that was announced came: not a file with wrong content.
        if let Some(announced) = announced
            && total < announced
        {
            return Err(format!("{TRUNCATED}: {total} of {announced} bytes"));
        }
    }
    Ok(None)
}

/// GETs `url` into memory: the update feed. A status outside 2xx and an answer longer than
/// `max_bytes` are errors.
pub fn http_get(
    url: &str,
    version: &str,
    accept: Option<&str>,
    max_bytes: u64,
) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    winhttp_get(
        url,
        version,
        accept,
        None,
        &mut |status, _, length| {
            if !(200..300).contains(&status) {
                return Err(format!("HTTP status {status}"));
            }
            match length {
                Some(len) if len > max_bytes => {
                    Err(format!("response too large ({len} bytes > {max_bytes})"))
                }
                _ => Ok(true),
            }
        },
        &mut |block| {
            if (body.len() + block.len()) as u64 > max_bytes {
                return Err(format!("response exceeded {max_bytes} bytes"));
            }
            body.extend_from_slice(block);
            Ok(true)
        },
    )?;
    Ok(body)
}

/// The transport of the pinned download over WinHTTP.
struct WinHttp {
    version: String,
}

impl Transport for WinHttp {
    fn get(&self, url: &str, range_from: Option<u64>, sink: &mut dyn Sink) -> Result<(), String> {
        let sink = std::cell::RefCell::new(sink);
        winhttp_get(
            url,
            &self.version,
            None,
            range_from,
            &mut |status, range, length| Ok(sink.borrow_mut().answer(status, range, length)),
            &mut |block| Ok(sink.borrow_mut().data(block)),
        )
    }
}

/// Downloads `url` to `dest` and checks its size and SHA-256 (see
/// [`fetch_verified_with`]) over WinHTTP.
pub fn fetch_verified(
    url: &str,
    version: &str,
    dest: &Path,
    size: u64,
    sha256: &str,
    progress: &mut dyn FnMut(u64) -> bool,
) -> Result<(), FetchError> {
    let transport: Arc<dyn Transport> = Arc::new(WinHttp {
        version: version.to_string(),
    });
    fetch_verified_with(&transport, url, dest, size, sha256, progress)
}

#[cfg(test)]
mod tests;
