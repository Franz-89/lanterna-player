//! Downloads one pinned file over HTTPS (the speech components on Linux and macOS): through a
//! partial file, with progress and cancellation, then the size and SHA-256 are checked before the
//! file is renamed into place. Redirects are followed only to `https` addresses (GitHub and Hugging
//! Face send the files from their CDNs).

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, SyncSender, sync_channel};
use std::time::{Duration, Instant, SystemTime};

pub use crate::common::util::decode_hex_32;
use sha2::{Digest, Sha256};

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

/// Redirects followed before giving up.
const MAX_REDIRECTS: usize = 5;
/// No byte for this long: the connection is dead.
const STALL: Duration = Duration::from_secs(60);

enum Piece {
    Data(Vec<u8>),
    End,
    Failed(FetchError),
}

/// The SHA-256 of a file, read in pieces.
pub fn sha256_file(path: &Path) -> std::io::Result<[u8; 32]> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            return Ok(hasher.finalize().into());
        }
        hasher.update(&buffer[..n]);
    }
}

/// The address a redirect from `current` to `location` leads to; only `https` is allowed, whatever
/// the first address was.
fn redirect_target(current: &str, location: &str) -> Result<String, FetchError> {
    let absolute = if let Some(rest) = location.strip_prefix("//") {
        // Protocol-relative: another host, same scheme (only https passes below).
        format!("https://{rest}")
    } else if location.starts_with('/') {
        let scheme_end = current.find("://").map_or(0, |i| i + 3);
        let host_end = current[scheme_end..]
            .find('/')
            .map_or(current.len(), |i| scheme_end + i);
        format!("{}{location}", &current[..host_end])
    } else {
        location.to_string()
    };
    if absolute.starts_with("https://") {
        Ok(absolute)
    } else {
        Err(FetchError::Network(
            "redirect to an address that is not https".into(),
        ))
    }
}

/// Opens `url` (following redirects) and sends the body in pieces; runs on its own thread so that
/// a connection that hangs never blocks the cancellation.
fn read_body(url: &str, version: &str, stall: Duration, tx: &SyncSender<Piece>) {
    let result = (|| -> Result<(), FetchError> {
        // `ring` has no post-quantum key exchange (rustls marks it deprecated for that); the
        // alternative, aws-lc, needs a C++ toolchain, and the hash of the file is checked anyway.
        #[allow(deprecated, reason = "ring is the provider that builds without CMake")]
        let provider = rustls::crypto::ring::default_provider();
        let tls = ureq::tls::TlsConfig::builder()
            .unversioned_rustls_crypto_provider(std::sync::Arc::new(provider))
            .build();
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .user_agent(format!("Lanterna/{version}"))
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            // Each read of the transport, the body's included: a server that stops sending ends
            // this thread by itself even when nobody is waiting for it any more. A slow download that
            // keeps delivering data is never cut, whatever its total time.
            .timeout_per_read(Some(stall))
            .build()
            .into();
        let mut current = url.to_string();
        for _ in 0..=MAX_REDIRECTS {
            let mut response = agent
                .get(&current)
                .call()
                .map_err(|e| FetchError::Network(e.to_string()))?;
            let status = response.status().as_u16();
            match status {
                200 => {
                    let mut body = response.body_mut().as_reader();
                    let mut buffer = vec![0u8; 64 * 1024];
                    loop {
                        match body.read(&mut buffer) {
                            Ok(0) => return Ok(()),
                            Ok(n) => {
                                if tx.send(Piece::Data(buffer[..n].to_vec())).is_err() {
                                    return Ok(());
                                }
                            }
                            Err(e) => {
                                return Err(FetchError::Network(format!(
                                    "the response was cut short: {e}"
                                )));
                            }
                        }
                    }
                }
                301 | 302 | 303 | 307 | 308 => {
                    let location = response
                        .headers()
                        .get("location")
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_string);
                    let location = location.ok_or_else(|| {
                        FetchError::Network(format!("status {status} without a location"))
                    })?;
                    current = redirect_target(&current, &location)?;
                }
                other => return Err(FetchError::Network(format!("status {other}"))),
            }
        }
        Err(FetchError::Network("too many redirects".into()))
    })();
    let _ = tx.send(match result {
        Ok(()) => Piece::End,
        Err(e) => Piece::Failed(e),
    });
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

/// Downloads `url` to `dest` through a partial file next to it, then checks its size and SHA-256
/// (lowercase hex) before renaming it into place. `progress(bytes so far)` returning false cancels;
/// it is also called while no data arrives, so a cancel is seen within a fraction of a second. The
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
        let (tx, rx) = sync_channel(8);
        let (url, version) = (url.to_string(), version.to_string());
        std::thread::Builder::new()
            .name("lanterna-download".into())
            .spawn(move || read_body(&url, &version, STALL, &tx))
            .map_err(|e| FetchError::Network(e.to_string()))?;
        let mut hasher = Sha256::new();
        let (mut done, mut last_data) = (0u64, Instant::now());
        loop {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(Piece::Data(bytes)) => {
                    done += bytes.len() as u64;
                    if done > size {
                        return Err(FetchError::Corrupt);
                    }
                    hasher.update(&bytes);
                    file.write_all(&bytes)
                        .map_err(|e| FetchError::Disk(format!("write failed: {e}")))?;
                    last_data = Instant::now();
                    if !progress(done) {
                        return Err(FetchError::Cancelled);
                    }
                }
                Ok(Piece::End) => break,
                Ok(Piece::Failed(e)) => return Err(e),
                Err(RecvTimeoutError::Timeout) => {
                    if !progress(done) {
                        return Err(FetchError::Cancelled);
                    }
                    if last_data.elapsed() > STALL {
                        return Err(FetchError::Network("the connection stalled".into()));
                    }
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(FetchError::Network("the download thread ended".into()));
                }
            }
        }
        file.flush().map_err(|e| FetchError::Disk(e.to_string()))?;
        // On disk before the rename publishes it: after a power cut a file of the right size must
        // not hold zero-filled blocks.
        file.sync_all()
            .map_err(|e| FetchError::Disk(e.to_string()))?;
        drop(file);
        if done != size || hasher.finalize().as_slice() != expected {
            return Err(FetchError::Corrupt);
        }
        std::fs::rename(&part, dest).map_err(|e| FetchError::Disk(e.to_string()))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

#[cfg(test)]
mod tests;
