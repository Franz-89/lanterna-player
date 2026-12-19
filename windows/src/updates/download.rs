//! WinHTTP downloads and SHA-256 (BCrypt), shared by the automatic updates and the speech
//! components: a streaming GET with progress and cancellation, hashing of files, hex helpers.

use std::cell::Cell;
use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::{Duration, SystemTime};

use lanterna_core::common::resume::{Resume, part_path, resume_decision};

use windows::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_ADDREQ_FLAG_REPLACE,
    WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_QUERY_CONTENT_LENGTH,
    WINHTTP_QUERY_CONTENT_RANGE, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetTimeouts,
};
use windows::Win32::Security::Cryptography::{
    BCRYPT_ALG_HANDLE, BCRYPT_HASH_HANDLE, BCRYPT_OBJECT_LENGTH,
    BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS, BCRYPT_SHA256_ALGORITHM, BCryptCloseAlgorithmProvider,
    BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash, BCryptGetProperty, BCryptHashData,
    BCryptOpenAlgorithmProvider,
};
use windows::core::{PCWSTR, w};

use crate::platform::util::wide;

const HTTP_TIMEOUT_MS: i32 = 15_000;
const HASH_BUF_BYTES: usize = 1024 * 1024;

pub fn decode_hex_32(hex: &str) -> Option<[u8; 32]> {
    let bytes = hex.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, &[hi_b, lo_b]) in bytes.as_chunks::<2>().0.iter().enumerate() {
        let hi = hex_nibble(hi_b)?;
        let lo = hex_nibble(lo_b)?;
        out[i] = (hi << 4) | lo;
    }
    Some(out)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub use lanterna_kit::platform::hex::encode_hex;

/// Computes the SHA-256 digest of a file using Windows BCrypt (streaming with a 1 MiB buffer).
pub fn sha256_file(path: &Path) -> io::Result<[u8; 32]> {
    let mut file = File::open(path)?;
    let alg = BcryptAlg::open_sha256()?;
    let obj_len = alg.object_length()? as usize;
    let mut hash_obj = vec![0u8; obj_len];
    let hash = BcryptHash::create(&alg, &mut hash_obj)?;

    let mut buf = vec![0u8; HASH_BUF_BYTES];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n])?;
    }
    hash.finish()
}

struct BcryptAlg(BCRYPT_ALG_HANDLE);

impl BcryptAlg {
    fn open_sha256() -> io::Result<Self> {
        let mut handle = BCRYPT_ALG_HANDLE::default();
        // SAFETY: valid out-pointer and static algorithm identifier.
        let status = unsafe {
            BCryptOpenAlgorithmProvider(
                &mut handle,
                BCRYPT_SHA256_ALGORITHM,
                None,
                BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0),
            )
        };
        status_to_io(status, "BCryptOpenAlgorithmProvider")?;
        Ok(Self(handle))
    }

    fn object_length(&self) -> io::Result<u32> {
        let mut len_bytes = [0u8; 4];
        let mut result_len = 0u32;
        // SAFETY: valid algorithm handle and output buffer for DWORD property.
        let status = unsafe {
            BCryptGetProperty(
                self.0.into(),
                BCRYPT_OBJECT_LENGTH,
                Some(&mut len_bytes),
                &mut result_len,
                0,
            )
        };
        status_to_io(status, "BCryptGetProperty")?;
        Ok(u32::from_ne_bytes(len_bytes))
    }
}

impl Drop for BcryptAlg {
    fn drop(&mut self) {
        // SAFETY: closing a handle opened by `BCryptOpenAlgorithmProvider`.
        unsafe {
            let _ = BCryptCloseAlgorithmProvider(self.0, 0);
        }
    }
}

struct BcryptHash(BCRYPT_HASH_HANDLE);

impl BcryptHash {
    fn create(alg: &BcryptAlg, obj_buf: &mut [u8]) -> io::Result<Self> {
        let mut handle = BCRYPT_HASH_HANDLE::default();
        // SAFETY: valid algorithm handle and hash-object buffer outliving `BcryptHash`.
        let status = unsafe { BCryptCreateHash(alg.0, &mut handle, Some(obj_buf), None, 0) };
        status_to_io(status, "BCryptCreateHash")?;
        Ok(Self(handle))
    }

    fn update(&self, data: &[u8]) -> io::Result<()> {
        // SAFETY: valid hash handle and input slice.
        let status = unsafe { BCryptHashData(self.0, data, 0) };
        status_to_io(status, "BCryptHashData")
    }

    fn finish(self) -> io::Result<[u8; 32]> {
        let mut digest = [0u8; 32];
        // SAFETY: valid hash handle and 32-byte digest buffer.
        let status = unsafe { BCryptFinishHash(self.0, &mut digest, 0) };
        status_to_io(status, "BCryptFinishHash")?;
        Ok(digest)
    }
}

impl Drop for BcryptHash {
    fn drop(&mut self) {
        // SAFETY: destroying a handle created by `BCryptCreateHash`.
        unsafe {
            let _ = BCryptDestroyHash(self.0);
        }
    }
}

fn status_to_io(status: windows::Win32::Foundation::NTSTATUS, what: &str) -> io::Result<()> {
    if status.is_ok() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "{what} failed: 0x{:08x}",
            status.0 as u32
        )))
    }
}

// ---------------------------------------------------------------------------- WinHTTP

#[derive(Debug, PartialEq, Eq)]
pub struct ParsedUrl {
    pub https: bool,
    pub host: String,
    pub port: u16,
    pub path_and_query: String,
}

pub fn parse_url(url: &str) -> Option<ParsedUrl> {
    let (https, rest, default_port) = if let Some(r) = url.strip_prefix("https://") {
        (true, r, 443u16)
    } else {
        let r = url.strip_prefix("http://")?;
        (false, r, 80u16)
    };
    let rest = rest.split('#').next().unwrap_or(rest);
    let (authority, path_and_query) = match rest.find(['/', '?']) {
        Some(idx) if rest.as_bytes()[idx] == b'/' => (&rest[..idx], rest[idx..].to_string()),
        Some(idx) => (&rest[..idx], format!("/{}", &rest[idx..])),
        None => (rest, "/".to_string()),
    };
    if authority.is_empty() {
        return None;
    }
    let (host, port) = if let Some(after_open) = authority.strip_prefix('[') {
        let close = after_open.find(']')?;
        let host = &after_open[..close];
        let rem = &after_open[close + 1..];
        let port = if let Some(p) = rem.strip_prefix(':') {
            p.parse::<u16>().ok()?
        } else if rem.is_empty() {
            default_port
        } else {
            return None;
        };
        (host, port)
    } else if let Some((h, p)) = authority.split_once(':') {
        (h, p.parse::<u16>().ok()?)
    } else {
        (authority, default_port)
    };
    if host.is_empty() {
        return None;
    }
    Some(ParsedUrl {
        https,
        host: host.to_string(),
        port,
        path_and_query,
    })
}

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

/// Reported by [`http_get`] when the progress callback asked to stop.
pub const CANCELLED: &str = "cancelled";

/// Starts the error of [`http_get`] when the response ended before the announced length.
pub const TRUNCATED: &str = "truncated response";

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
    let mut buf = [0u16; 512];
    let mut len = std::mem::size_of_val(&buf) as u32;
    // SAFETY: the buffer and its byte length are valid for the call (the caller vouches for `req`).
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

/// Downloads `url` into `sink`. `progress(received, total)` runs after every block (`total` is
/// the Content-Length when the server sends one); returning false stops the transfer with
/// [`CANCELLED`].
pub fn http_get(
    url: &str,
    version: &str,
    accept: Option<&str>,
    max_bytes: u64,
    sink: &mut impl Write,
    progress: &mut dyn FnMut(u64, Option<u64>) -> bool,
) -> Result<(), String> {
    http_get_with(
        url,
        version,
        accept,
        max_bytes,
        None,
        sink,
        &mut |_, _, _| Ok(()),
        progress,
    )
}

/// What [`http_get_with`] asks about an answer: sink, status, `Content-Range`.
pub type ResponseCheck<'a, W> = dyn FnMut(&mut W, u16, Option<&str>) -> Result<(), String> + 'a;

/// [`http_get`] that can ask for the bytes from `range_from` on (`Range: bytes=<n>-`). The answer is
/// not judged here: `on_response(sink, status, content-range)` runs before the first byte of the body
/// and decides what the status means (an `Err` ends the transfer with that text). Without a range
/// only a 2xx answer gets that far.
#[allow(clippy::too_many_arguments)]
pub fn http_get_with<W: Write>(
    url: &str,
    version: &str,
    accept: Option<&str>,
    max_bytes: u64,
    range_from: Option<u64>,
    sink: &mut W,
    on_response: &mut ResponseCheck<W>,
    progress: &mut dyn FnMut(u64, Option<u64>) -> bool,
) -> Result<(), String> {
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

        let host_w = wide(&parsed.host);
        let connect = WinHttpConnect(session.0, PCWSTR(host_w.as_ptr()), parsed.port, 0);
        if connect.is_null() {
            return Err(format!(
                "WinHttpConnect failed: {}",
                windows::core::Error::from_thread()
            ));
        }
        let connect = WinHttpHandle(connect);

        let path_w = wide(&parsed.path_and_query);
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
        if range_from.is_none() && !(200..300).contains(&status) {
            return Err(format!("HTTP status {status}"));
        }

        // As text: the number form is 32 bits wide and a model file is larger than that.
        let content_len = query_header_text(req.0, WINHTTP_QUERY_CONTENT_LENGTH)
            .and_then(|v| parse_content_length(&v));
        if let Some(len) = content_len
            && len > max_bytes
        {
            return Err(format!("response too large ({len} bytes > {max_bytes})"));
        }
        let announced = content_len.filter(|&len| len != 0);

        let content_range = query_header_text(req.0, WINHTTP_QUERY_CONTENT_RANGE);
        on_response(sink, status as u16, content_range.as_deref())?;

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
                if total > max_bytes {
                    return Err(format!("response exceeded {max_bytes} bytes"));
                }
                sink.write_all(&buf[..n])
                    .map_err(|e| format!("write failed: {e}"))?;
                if !progress(total, announced) {
                    return Err(CANCELLED.into());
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
    Ok(())
}

/// Why [`fetch_verified`] did not leave a file behind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    Cancelled,
    /// The connection or the server failed.
    Network(String),
    /// The disk refused the file.
    Disk(String),
    /// What arrived has the wrong size or hash.
    Corrupt,
}

/// Deletes the `.part` files under `root` that were last written more than `older_than` ago: what a
/// download that was killed left behind. Returns how many it removed. A missing folder is fine.
pub fn remove_stale_parts(root: &Path, older_than: Duration) -> usize {
    let Ok(entries) = std::fs::read_dir(root) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_dir() {
            removed += remove_stale_parts(&path, older_than);
        } else if path.extension().is_some_and(|e| e == "part")
            && meta
                .modified()
                .ok()
                .and_then(|m| SystemTime::now().duration_since(m).ok())
                .is_some_and(|age| age > older_than)
            && std::fs::remove_file(&path).is_ok()
        {
            removed += 1;
        }
    }
    removed
}

/// The `Disk` text of a download that found its partial file in use by another one.
const BUSY: &str = "the file is being downloaded by another run";
/// What the response callback answers when the kept bytes cannot be continued.
const REFETCH: &str = "refetch";

/// What a failure text of [`http_get_with`] means for [`fetch_verified`].
fn classify_http_error(e: &str) -> FetchError {
    match e {
        CANCELLED => FetchError::Cancelled,
        e if e.starts_with("write failed") => FetchError::Disk(e.to_string()),
        e if e.starts_with("response ") => FetchError::Corrupt,
        // The connection broke off: the file is not wrong, it is not all there. Try again later.
        e => FetchError::Network(e.to_string()),
    }
}

/// What the length of the finished file says: a file shorter than the pinned size was cut off (a
/// network failure, the bytes are kept for the next try), a longer one is wrong.
fn check_length(on_disk: u64, size: u64) -> Result<(), FetchError> {
    match on_disk.cmp(&size) {
        std::cmp::Ordering::Less => Err(FetchError::Network(format!(
            "{TRUNCATED}: {on_disk} of {size} bytes"
        ))),
        std::cmp::Ordering::Equal => Ok(()),
        std::cmp::Ordering::Greater => Err(FetchError::Corrupt),
    }
}

/// Downloads `url` to `dest` through the partial file `<dest>.part` next to it, then checks its size and
/// SHA-256 (lowercase hex) before renaming it into place. `progress(bytes so far)` returning false cancels.
///
/// The partial file is kept when the transfer is interrupted (`Network`, `Cancelled`) and the next call
/// continues it with `Range: bytes=<length>-` when the server answers `206` for exactly those bytes
/// (see [`resume_decision`]); any other answer starts again from the first byte. The whole file, the
/// kept bytes included, is hashed before the rename. On `Corrupt` and `Disk` the partial file is
/// removed. A partial file is locked while it is written: a second download of the same target at the
/// same time fails with `Disk`.
pub fn fetch_verified(
    url: &str,
    version: &str,
    dest: &Path,
    size: u64,
    sha256: &str,
    progress: &mut dyn FnMut(u64) -> bool,
) -> Result<(), FetchError> {
    let expected = decode_hex_32(sha256).ok_or(FetchError::Corrupt)?;
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir).map_err(|e| FetchError::Disk(e.to_string()))?;
    }
    let part = part_path(dest);
    let result = (|| {
        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(&part)
            .map_err(|e| FetchError::Disk(e.to_string()))?;
        match file.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => {
                // Not ours to delete: another download of this file is writing it.
                return Err(FetchError::Disk(BUSY.into()));
            }
            Err(std::fs::TryLockError::Error(_)) => {}
        }
        let disk = |e: io::Error| FetchError::Disk(e.to_string());
        let mut asked = file.metadata().map_err(disk)?.len();
        if asked > size {
            file.set_len(0).map_err(disk)?;
            asked = 0;
        }
        // The bytes before the one the next received byte lands on.
        let base = Cell::new(asked);
        while asked < size {
            base.set(asked);
            let range = (asked > 0).then_some(asked);
            let got = http_get_with(
                url,
                version,
                None,
                size,
                range,
                &mut file,
                &mut |file, status, content_range| {
                    let Some(offset) = range else {
                        return Ok(());
                    };
                    let write_failed = |e: io::Error| format!("write failed: {e}");
                    match resume_decision(offset, status, content_range, size) {
                        Resume::Append => file.seek(SeekFrom::Start(offset)).map(|_| ()),
                        Resume::FromStart => {
                            base.set(0);
                            file.set_len(0)
                                .and_then(|()| file.seek(SeekFrom::Start(0)).map(|_| ()))
                        }
                        Resume::Refetch => return Err(REFETCH.into()),
                    }
                    .map_err(write_failed)
                },
                &mut |received, _| progress(base.get() + received),
            );
            match got {
                Err(e) if e == REFETCH => {
                    // The kept bytes cannot be continued: once more from the first byte.
                    file.set_len(0).map_err(disk)?;
                    asked = 0;
                }
                Err(e) => return Err(classify_http_error(&e)),
                Ok(()) => break,
            }
        }
        file.flush().map_err(disk)?;
        // On disk before the rename publishes it: after a power cut a file of the right size must
        // not hold zero-filled blocks.
        file.sync_all().map_err(disk)?;
        let on_disk = file.metadata().map_err(disk)?.len();
        drop(file);
        check_length(on_disk, size)?;
        if sha256_file(&part).map_err(disk)? != expected {
            return Err(FetchError::Corrupt);
        }
        // Hashing a large file takes a while: a cancellation that came meanwhile must not publish it.
        if !progress(on_disk) {
            return Err(FetchError::Cancelled);
        }
        let _ = std::fs::remove_file(dest);
        std::fs::rename(&part, dest).map_err(disk)
    })();
    // An interrupted transfer keeps its bytes for the next try; a busy file is another download's.
    let remove = match &result {
        Err(FetchError::Corrupt) => true,
        Err(FetchError::Disk(m)) => m != BUSY,
        // A partial file with nothing in it is not worth keeping.
        Err(_) => std::fs::metadata(&part).is_ok_and(|m| m.len() == 0),
        Ok(()) => false,
    };
    if remove {
        let _ = std::fs::remove_file(&part);
    }
    result
}

#[cfg(test)]
mod tests;
