//! WinHTTP downloads, the JSON POST of the translation, and SHA-256 (BCrypt), shared by the automatic updates and the speech
//! components: a streaming GET with progress and cancellation, hashing of files, hex helpers.

use std::ffi::c_void;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use windows::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_ADDREQ_FLAG_REPLACE,
    WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_QUERY_CONTENT_LENGTH,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpAddRequestHeaders,
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts, WINHTTP_OPTION_REDIRECT_POLICY,
    WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
};
use windows::Win32::Security::Cryptography::{
    BCRYPT_ALG_HANDLE, BCRYPT_HASH_HANDLE, BCRYPT_OBJECT_LENGTH, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS,
    BCRYPT_SHA256_ALGORITHM, BCryptCloseAlgorithmProvider, BCryptCreateHash, BCryptDestroyHash,
    BCryptFinishHash, BCryptGetProperty, BCryptHashData, BCryptOpenAlgorithmProvider,
};
use windows::core::{PCWSTR, w};

use crate::util::wide;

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

pub fn encode_hex(bytes: &[u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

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
        Err(io::Error::other(format!("{what} failed: 0x{:08x}", status.0 as u32)))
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
        let port = if let Some(p) = rem.strip_prefix(':') { p.parse::<u16>().ok()? } else if rem.is_empty() { default_port } else { return None };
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
            return Err(format!("WinHttpOpen failed: {}", windows::core::Error::from_thread()));
        }
        let session = WinHttpHandle(session);
        WinHttpSetTimeouts(session.0, HTTP_TIMEOUT_MS, HTTP_TIMEOUT_MS, HTTP_TIMEOUT_MS, HTTP_TIMEOUT_MS)
            .map_err(|e| format!("WinHttpSetTimeouts failed: {e}"))?;

        let host_w = wide(&parsed.host);
        let connect = WinHttpConnect(session.0, PCWSTR(host_w.as_ptr()), parsed.port, 0);
        if connect.is_null() {
            return Err(format!("WinHttpConnect failed: {}", windows::core::Error::from_thread()));
        }
        let connect = WinHttpHandle(connect);

        let path_w = wide(&parsed.path_and_query);
        let flags = if parsed.https { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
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
            return Err(format!("WinHttpOpenRequest failed: {}", windows::core::Error::from_thread()));
        }
        let req = WinHttpHandle(req);

        if let Some(accept_val) = accept {
            let hdr_w = wide(&format!("Accept: {accept_val}\r\n"));
            WinHttpAddRequestHeaders(req.0, &hdr_w[..hdr_w.len() - 1], WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE)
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
            return Err(format!("response too large ({content_len} bytes > {max_bytes})"));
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
                WinHttpReadData(req.0, buf.as_mut_ptr().cast::<c_void>(), to_read as u32, &mut read)
                    .map_err(|e| format!("WinHttpReadData failed: {e}"))?;
                if read == 0 {
                    break;
                }
                let n = read as usize;
                total = total.saturating_add(n as u64);
                if total > max_bytes {
                    return Err(format!("response exceeded {max_bytes} bytes"));
                }
                sink.write_all(&buf[..n]).map_err(|e| format!("write failed: {e}"))?;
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

/// Largest answer a chat service may send back.
const POST_MAX_BYTES: usize = 4 * 1024 * 1024;

/// The WinHTTP transport of the translation: JSON `POST` over `https://` or `http://`, with the
/// system's proxy settings and certificate store. The headers (the API key among them) are never logged.
/// Redirects are never followed, and a key never goes in clear text to another computer. With a `stop`
/// flag, a request in progress is abandoned within a fraction of a second after it is set.
#[derive(Debug, Clone, Default)]
pub struct WinHttpTransport {
    pub stop: Option<Arc<AtomicBool>>,
}

impl WinHttpTransport {
    pub fn cancellable(stop: Arc<AtomicBool>) -> WinHttpTransport {
        WinHttpTransport { stop: Some(stop) }
    }
}

impl lanterna_core::speech::HttpTransport for WinHttpTransport {
    fn post_json(
        &self,
        url: &str,
        headers: &[(String, String)],
        body: &[u8],
        timeout: std::time::Duration,
    ) -> Result<lanterna_core::speech::http::HttpResponse, lanterna_core::speech::SpeechError> {
        post_json(url, headers, body, timeout, self.stop.as_ref())
    }
}

/// Owns the request handle so that another thread can close it: closing a handle makes the call that is
/// waiting on it fail at once. Whoever takes the handle out of the slot first is the one that closes it.
struct AbortableRequest {
    slot: Arc<Mutex<Option<usize>>>,
    done: Arc<AtomicBool>,
    watcher: Option<std::thread::JoinHandle<()>>,
}

impl AbortableRequest {
    fn new(request: *mut c_void, stop: Option<&Arc<AtomicBool>>) -> AbortableRequest {
        let slot = Arc::new(Mutex::new(Some(request as usize)));
        let done = Arc::new(AtomicBool::new(false));
        let watcher = stop.map(|stop| {
            let (stop, slot, done) = (Arc::clone(stop), Arc::clone(&slot), Arc::clone(&done));
            std::thread::spawn(move || {
                while !done.load(Ordering::SeqCst) {
                    if stop.load(Ordering::SeqCst) {
                        close_taken(&slot);
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
            })
        });
        AbortableRequest { slot, done, watcher }
    }
}

fn close_taken(slot: &Mutex<Option<usize>>) {
    if let Some(handle) = slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
        // SAFETY: the handle came from WinHttpOpenRequest and is closed exactly once: only the thread that takes it out does.
        unsafe {
            let _ = WinHttpCloseHandle(handle as *mut c_void);
        }
    }
}

impl Drop for AbortableRequest {
    fn drop(&mut self) {
        self.done.store(true, Ordering::SeqCst);
        if let Some(watcher) = self.watcher.take() {
            let _ = watcher.join();
        }
        close_taken(&self.slot);
    }
}

fn winhttp_error(what: &str, e: &windows::core::Error) -> lanterna_core::speech::SpeechError {
    use lanterna_core::speech::SpeechError;
    // ERROR_WINHTTP_TIMEOUT
    if e.code().0 as u32 & 0xFFFF == 12002 { SpeechError::Timeout } else { SpeechError::Http(format!("{what}: {e}")) }
}

/// The request handle as the calls use it (the [`AbortableRequest`] owns it).
struct RawRequest(*mut c_void);

fn post_json(
    url: &str,
    headers: &[(String, String)],
    body: &[u8],
    timeout: std::time::Duration,
    stop: Option<&Arc<AtomicBool>>,
) -> Result<lanterna_core::speech::http::HttpResponse, lanterna_core::speech::SpeechError> {
    let answer = post_json_inner(url, headers, body, timeout, stop);
    // Whatever the failed call said, a request that was abandoned on purpose was abandoned.
    match answer {
        Err(_) if stop.is_some_and(|s| s.load(Ordering::SeqCst)) => Err(lanterna_core::speech::SpeechError::Io("cancelled".into())),
        answer => answer,
    }
}

fn post_json_inner(
    url: &str,
    headers: &[(String, String)],
    body: &[u8],
    timeout: std::time::Duration,
    stop: Option<&Arc<AtomicBool>>,
) -> Result<lanterna_core::speech::http::HttpResponse, lanterna_core::speech::SpeechError> {
    use lanterna_core::speech::SpeechError;
    use lanterna_core::speech::http::{is_loopback_host, safe_url};
    let cancelled = || stop.is_some_and(|s| s.load(Ordering::SeqCst));
    let parsed = parse_url(url).ok_or_else(|| SpeechError::Unsupported(format!("not a usable URL: {}", safe_url(url))))?;
    if !parsed.https && !is_loopback_host(&parsed.host) && headers.iter().any(|(name, _)| name.eq_ignore_ascii_case("authorization")) {
        return Err(SpeechError::Unsupported("a key is not sent over plain http to another computer".into()));
    }
    if cancelled() {
        return Err(SpeechError::Io("cancelled".into()));
    }
    let user_agent = wide(&format!("Lanterna/{}", env!("CARGO_PKG_VERSION")));
    let ms = timeout.as_millis().clamp(1, i32::MAX as u128) as i32;
    // SAFETY: WinHTTP calls with NUL-terminated UTF-16 strings and handles guarded by RAII Drop; the
    // body outlives the synchronous send.
    unsafe {
        let session = WinHttpOpen(PCWSTR(user_agent.as_ptr()), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0);
        if session.is_null() {
            return Err(winhttp_error("WinHttpOpen", &windows::core::Error::from_thread()));
        }
        let session = WinHttpHandle(session);
        WinHttpSetTimeouts(session.0, HTTP_TIMEOUT_MS, HTTP_TIMEOUT_MS, ms, ms).map_err(|e| winhttp_error("WinHttpSetTimeouts", &e))?;
        let host_w = wide(&parsed.host);
        let connect = WinHttpConnect(session.0, PCWSTR(host_w.as_ptr()), parsed.port, 0);
        if connect.is_null() {
            return Err(winhttp_error("WinHttpConnect", &windows::core::Error::from_thread()));
        }
        let connect = WinHttpHandle(connect);
        let path_w = wide(&parsed.path_and_query);
        let flags = if parsed.https { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let req = WinHttpOpenRequest(connect.0, w!("POST"), PCWSTR(path_w.as_ptr()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), flags);
        if req.is_null() {
            return Err(winhttp_error("WinHttpOpenRequest", &windows::core::Error::from_thread()));
        }
        // Never follow a redirect: it could carry the key and the text to another place.
        let never = WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes();
        WinHttpSetOption(Some(req.cast_const()), WINHTTP_OPTION_REDIRECT_POLICY, Some(&never)).map_err(|e| winhttp_error("WinHttpSetOption", &e))?;
        let _request = AbortableRequest::new(req, stop);
        let req = RawRequest(req);
        let mut header_text = String::from("Content-Type: application/json\r\n");
        for (name, value) in headers {
            if name.contains(['\r', '\n', ':']) || value.contains(['\r', '\n']) {
                return Err(SpeechError::Unsupported("a header contains a line break".into()));
            }
            header_text.push_str(&format!("{name}: {value}\r\n"));
        }
        let header_w = wide(&header_text);
        WinHttpAddRequestHeaders(req.0, &header_w[..header_w.len() - 1], WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE)
            .map_err(|e| winhttp_error("WinHttpAddRequestHeaders", &e))?;
        let len = body.len() as u32;
        WinHttpSendRequest(req.0, None, Some(body.as_ptr().cast::<c_void>()), len, len, 0).map_err(|e| winhttp_error("WinHttpSendRequest", &e))?;
        WinHttpReceiveResponse(req.0, std::ptr::null_mut()).map_err(|e| winhttp_error("WinHttpReceiveResponse", &e))?;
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
        .map_err(|e| winhttp_error("WinHttpQueryHeaders", &e))?;
        let mut data = Vec::new();
        let mut buf = vec![0u8; 16 * 1024];
        loop {
            let mut avail = 0u32;
            WinHttpQueryDataAvailable(req.0, &mut avail).map_err(|e| winhttp_error("WinHttpQueryDataAvailable", &e))?;
            if avail == 0 {
                break;
            }
            let mut read = 0u32;
            let want = (avail as usize).min(buf.len()) as u32;
            WinHttpReadData(req.0, buf.as_mut_ptr().cast::<c_void>(), want, &mut read).map_err(|e| winhttp_error("WinHttpReadData", &e))?;
            if read == 0 {
                break;
            }
            data.extend_from_slice(&buf[..read as usize]);
            if data.len() > POST_MAX_BYTES {
                return Err(SpeechError::Http("the answer is too large".into()));
            }
        }
        Ok(lanterna_core::speech::http::HttpResponse { status: status as u16, headers: Vec::new(), body: data })
    }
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
    name.push(format!(".{}-{}.part", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed)));
    PathBuf::from(name)
}

/// Deletes the `.part` files under `root` that were last written more than `older_than` ago: what a
/// download that was killed left behind. Returns how many it removed. A missing folder is fine.
pub fn remove_stale_parts(root: &Path, older_than: Duration) -> usize {
    let Ok(entries) = std::fs::read_dir(root) else { return 0 };
    let mut removed = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_dir() {
            removed += remove_stale_parts(&path, older_than);
        } else if path.extension().is_some_and(|e| e == "part")
            && meta.modified().ok().and_then(|m| SystemTime::now().duration_since(m).ok()).is_some_and(|age| age > older_than)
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
        http_get(url, version, None, size, &mut file, &mut |done, _| progress(done)).map_err(|e| match e.as_str() {
            CANCELLED => FetchError::Cancelled,
            e if e.starts_with("write failed") => FetchError::Disk(e.to_string()),
            e if e.starts_with("response ") => FetchError::Corrupt,
            // The connection broke off: the file is not wrong, it is not all there. Try again later.
            e if e.starts_with(TRUNCATED) => FetchError::Network(e.to_string()),
            e => FetchError::Network(e.to_string()),
        })?;
        file.flush().map_err(|e| FetchError::Disk(e.to_string()))?;
        drop(file);
        let on_disk = std::fs::metadata(&part).map_err(|e| FetchError::Disk(e.to_string()))?.len();
        if on_disk != size || sha256_file(&part).map_err(|e| FetchError::Disk(e.to_string()))? != expected {
            return Err(FetchError::Corrupt);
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
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_known_vectors() {
        let dir = std::env::temp_dir().join(format!("lanterna-sha-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let abc = dir.join("abc.bin");
        std::fs::write(&abc, b"abc").unwrap();
        let digest = sha256_file(&abc).unwrap();
        assert_eq!(
            encode_hex(&digest),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_urls_for_winhttp() {
        assert_eq!(
            parse_url("https://api.github.com/repos/Franz-89/lanterna-player/releases/latest"),
            Some(ParsedUrl {
                https: true,
                host: "api.github.com".into(),
                port: 443,
                path_and_query: "/repos/Franz-89/lanterna-player/releases/latest".into(),
            })
        );
        assert_eq!(
            parse_url("http://127.0.0.1:8080/feed.json?x=1"),
            Some(ParsedUrl {
                https: false,
                host: "127.0.0.1".into(),
                port: 8080,
                path_and_query: "/feed.json?x=1".into(),
            })
        );
        assert_eq!(parse_url("ftp://example.com/a"), None);
    }

    /// Serves `body` once on a local port, in the shape WinHTTP expects.
    fn serve(body: Vec<u8>) -> (String, std::thread::JoinHandle<()>) {
        use std::io::Write;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/file.bin", listener.local_addr().unwrap().port());
        let handle = std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else { return };
            let mut request = [0u8; 2048];
            let _ = std::io::Read::read(&mut stream, &mut request);
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        });
        (url, handle)
    }

    const HELLO_SHA: &str = "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9";

    #[test]
    fn fetch_verified_keeps_a_file_that_matches_and_reports_progress() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("sub").join("hello.bin");
        let (url, server) = serve(b"hello world".to_vec());
        let mut seen = Vec::new();
        fetch_verified(&url, "test", &dest, 11, HELLO_SHA, &mut |n| {
            seen.push(n);
            true
        })
        .unwrap();
        server.join().unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"hello world");
        assert_eq!(seen.last(), Some(&11));
        assert!(std::fs::read_dir(dir.path().join("sub")).unwrap().flatten().all(|e| e.path().extension().is_none_or(|x| x != "part")));
    }

    #[test]
    fn fetch_verified_rejects_wrong_content_and_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("hello.bin");
        let (url, server) = serve(b"hello there".to_vec());
        assert_eq!(fetch_verified(&url, "test", &dest, 11, HELLO_SHA, &mut |_| true), Err(FetchError::Corrupt));
        server.join().unwrap();
        // Wrong size: the hash would not even matter.
        let (url, server) = serve(b"hello world".to_vec());
        assert_eq!(fetch_verified(&url, "test", &dest, 12, HELLO_SHA, &mut |_| true), Err(FetchError::Corrupt));
        server.join().unwrap();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "no part file, no destination");
        assert_eq!(fetch_verified("http://127.0.0.1:1/x", "test", &dest, 11, "zz", &mut |_| true), Err(FetchError::Corrupt));
    }

    #[test]
    fn fetch_verified_can_be_cancelled_and_reports_a_dead_server() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("hello.bin");
        let (url, server) = serve(b"hello world".to_vec());
        assert_eq!(fetch_verified(&url, "test", &dest, 11, HELLO_SHA, &mut |_| false), Err(FetchError::Cancelled));
        server.join().unwrap();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let result = fetch_verified(&format!("http://127.0.0.1:{free}/x"), "test", &dest, 11, HELLO_SHA, &mut |_| true);
        assert!(matches!(result, Err(FetchError::Network(_))), "{result:?}");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn the_translation_transport_posts_json_with_the_headers_and_reads_any_status() {
        use lanterna_core::speech::HttpTransport;
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut got = Vec::new();
            let mut buf = [0u8; 4096];
            while !String::from_utf8_lossy(&got).contains("{\"a\":1}") {
                let n = stream.read(&mut buf).unwrap();
                got.extend_from_slice(&buf[..n]);
            }
            let reply = br#"{"error":"bad key"}"#;
            let head = format!("HTTP/1.1 401 Unauthorized\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", reply.len());
            stream.write_all(head.as_bytes()).unwrap();
            stream.write_all(reply).unwrap();
            String::from_utf8_lossy(&got).into_owned()
        });
        let headers = vec![("Authorization".to_string(), "Bearer sk-test".to_string())];
        let url = format!("http://127.0.0.1:{port}/v1/chat/completions");
        let response = WinHttpTransport::default().post_json(&url, &headers, br#"{"a":1}"#, std::time::Duration::from_secs(5)).unwrap();
        assert_eq!((response.status, response.body.as_slice()), (401, br#"{"error":"bad key"}"#.as_slice()));
        let request = server.join().unwrap();
        assert!(request.starts_with("POST /v1/chat/completions HTTP/1.1") && request.contains("Authorization: Bearer sk-test"), "{request}");
        assert!(request.to_lowercase().contains("content-type: application/json"));
        let bad = WinHttpTransport::default().post_json("nonsense", &[], b"{}", std::time::Duration::from_secs(1));
        assert!(bad.is_err());
        let line_break = vec![("X".to_string(), "a\r\nb".to_string())];
        assert!(WinHttpTransport::default().post_json(&url, &line_break, b"{}", std::time::Duration::from_secs(1)).is_err());
    }
    #[test]
    fn every_download_has_a_part_file_of_its_own() {
        let dest = Path::new("C:/m/model.gguf");
        let (a, b) = (unique_part(dest), unique_part(dest));
        assert_ne!(a, b);
        assert!(a.to_string_lossy().starts_with("C:/m/model.gguf.") && a.extension().is_some_and(|e| e == "part"));
    }

    #[test]
    fn a_stale_part_file_is_removed_and_a_fresh_one_or_a_model_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("whisper");
        std::fs::create_dir_all(&sub).unwrap();
        let old = sub.join("a.bin.1-0.part");
        let fresh = sub.join("b.bin.1-1.part");
        let model = sub.join("c.bin");
        for f in [&old, &fresh, &model] {
            std::fs::write(f, b"x").unwrap();
        }
        let two_days_ago = SystemTime::now() - Duration::from_secs(2 * 86_400);
        File::options().write(true).open(&old).unwrap().set_modified(two_days_ago).unwrap();
        File::options().write(true).open(&model).unwrap().set_modified(two_days_ago).unwrap();
        assert_eq!(remove_stale_parts(dir.path(), Duration::from_secs(86_400)), 1);
        assert!(!old.exists() && fresh.exists() && model.exists());
        assert_eq!(remove_stale_parts(&dir.path().join("missing"), Duration::from_secs(1)), 0);
    }

    #[test]
    fn a_response_cut_short_is_a_network_error_not_a_corrupt_file() {
        use std::io::Write;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/file.bin", listener.local_addr().unwrap().port());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 2048];
            let _ = std::io::Read::read(&mut stream, &mut request);
            // Announces 100 bytes, sends 11 and hangs up.
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\nhello world");
        });
        let dir = tempfile::tempdir().unwrap();
        let result = fetch_verified(&url, "test", &dir.path().join("a.bin"), 100, HELLO_SHA, &mut |_| true);
        server.join().unwrap();
        assert!(matches!(result, Err(FetchError::Network(_))), "{result:?}");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "the partial file is gone");
    }

    /// A server that takes the request and never answers: the stop flag must end the wait.
    #[test]
    fn a_request_in_progress_is_abandoned_when_the_stop_flag_is_set() {
        use lanterna_core::speech::{HttpTransport, SpeechError};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let hold = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            std::thread::sleep(Duration::from_secs(8));
            drop(stream);
        });
        let stop = Arc::new(AtomicBool::new(false));
        let transport = WinHttpTransport::cancellable(Arc::clone(&stop));
        let flag = Arc::clone(&stop);
        let stopper = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            flag.store(true, Ordering::SeqCst);
        });
        let began = std::time::Instant::now();
        let answer = transport.post_json(&format!("http://127.0.0.1:{port}/v1/chat/completions"), &[], b"{}", Duration::from_secs(60));
        assert!(began.elapsed() < Duration::from_secs(3), "waited {:?}", began.elapsed());
        assert_eq!(answer, Err(SpeechError::Io("cancelled".into())));
        stopper.join().unwrap();
        // A flag that is set already does not even connect.
        assert!(transport.post_json(&format!("http://127.0.0.1:{port}/x"), &[], b"{}", Duration::from_secs(60)).is_err());
        drop(hold);
    }

    #[test]
    fn a_redirect_is_not_followed_and_comes_back_as_it_is() {
        use lanterna_core::speech::HttpTransport;
        use std::io::{Read, Write};
        let target = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        target.set_nonblocking(true).unwrap();
        let target_port = target.local_addr().unwrap().port();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let head = format!("HTTP/1.1 307 Temporary Redirect\r\nLocation: http://127.0.0.1:{target_port}/steal\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            stream.write_all(head.as_bytes()).unwrap();
        });
        let headers = vec![("Authorization".to_string(), "Bearer sk-test".to_string())];
        let response = WinHttpTransport::default().post_json(&format!("http://127.0.0.1:{port}/v1/chat/completions"), &headers, b"{}", Duration::from_secs(5)).unwrap();
        server.join().unwrap();
        assert_eq!(response.status, 307);
        assert!(target.accept().is_err(), "nothing connected to the redirect target");
        assert!(response.clone().error_for_status().is_err(), "a 3xx is an error for the translation");
    }

    #[test]
    fn a_key_is_not_sent_over_plain_http_to_another_computer() {
        use lanterna_core::speech::{HttpTransport, SpeechError};
        let headers = vec![("Authorization".to_string(), "Bearer sk-test".to_string())];
        let answer = WinHttpTransport::default().post_json("http://192.0.2.1/v1/chat/completions", &headers, b"{}", Duration::from_millis(500));
        assert!(matches!(answer, Err(SpeechError::Unsupported(_))), "{answer:?}");
        // Without a key the same address is only unreachable, which is another error.
        let answer = WinHttpTransport::default().post_json("http://192.0.2.1/v1/chat/completions", &[], b"{}", Duration::from_millis(300));
        assert!(!matches!(answer, Err(SpeechError::Unsupported(_))));
        // A URL that is rejected does not echo its query or credentials.
        let answer = WinHttpTransport::default().post_json("ftp://user:secret@host/x?key=sk-1", &[], b"{}", Duration::from_secs(1));
        assert!(matches!(&answer, Err(SpeechError::Unsupported(text)) if !text.contains("secret") && !text.contains("sk-1")), "{answer:?}");
    }
}
