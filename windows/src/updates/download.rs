//! WinHTTP downloads and SHA-256 (BCrypt), shared by the automatic updates and the speech
//! components: a streaming GET with progress and cancellation, hashing of files, hex helpers.

use std::ffi::c_void;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use windows::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_ADDREQ_FLAG_REPLACE,
    WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_QUERY_CONTENT_LENGTH,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpAddRequestHeaders,
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetTimeouts,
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

        if let Some(accept_val) = accept {
            let hdr_w = wide(&format!("Accept: {accept_val}\r\n"));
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
        if !(200..300).contains(&status) {
            return Err(format!("HTTP status {status}"));
        }

        let mut content_len = 0u32;
        let mut content_len_size = std::mem::size_of::<u32>() as u32;
        if WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut content_len).cast::<c_void>()),
            &mut content_len_size,
            std::ptr::null_mut(),
        )
        .is_ok()
            && u64::from(content_len) > max_bytes
        {
            return Err(format!(
                "response too large ({content_len} bytes > {max_bytes})"
            ));
        }
        let announced = (content_len != 0).then_some(u64::from(content_len));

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

/// A name for the partial file of one download of `dest` that no other run uses (process id and a counter).
fn unique_part(dest: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut name = dest.as_os_str().to_owned();
    name.push(format!(
        ".{}-{}.part",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    PathBuf::from(name)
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

/// Downloads `url` to `dest` through a partial file next to it, then checks its size and SHA-256 (lowercase
/// hex) before renaming it into place. `progress(bytes so far)` returning false cancels. The
/// partial file is removed on every failure.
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
    let part = unique_part(dest);
    let result = (|| {
        let mut file = File::create(&part).map_err(|e| FetchError::Disk(e.to_string()))?;
        http_get(url, version, None, size, &mut file, &mut |done, _| {
            progress(done)
        })
        .map_err(|e| match e.as_str() {
            CANCELLED => FetchError::Cancelled,
            e if e.starts_with("write failed") => FetchError::Disk(e.to_string()),
            e if e.starts_with("response ") => FetchError::Corrupt,
            // The connection broke off: the file is not wrong, it is not all there. Try again later.
            e if e.starts_with(TRUNCATED) => FetchError::Network(e.to_string()),
            e => FetchError::Network(e.to_string()),
        })?;
        file.flush().map_err(|e| FetchError::Disk(e.to_string()))?;
        drop(file);
        let on_disk = std::fs::metadata(&part)
            .map_err(|e| FetchError::Disk(e.to_string()))?
            .len();
        if on_disk != size
            || sha256_file(&part).map_err(|e| FetchError::Disk(e.to_string()))? != expected
        {
            return Err(FetchError::Corrupt);
        }
        // Hashing a large file takes a while: a cancellation that came meanwhile must not publish it.
        if !progress(on_disk) {
            return Err(FetchError::Cancelled);
        }
        let _ = std::fs::remove_file(dest);
        std::fs::rename(&part, dest).map_err(|e| FetchError::Disk(e.to_string()))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

#[cfg(test)]
mod tests;
