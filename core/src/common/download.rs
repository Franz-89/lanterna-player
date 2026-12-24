//! Downloads one pinned file (the speech components, the Windows updater): through a partial file,
//! with progress and cancellation, then the size and SHA-256 are checked before the file is renamed
//! into place. This module is the whole procedure; what differs per platform is only the
//! [`Transport`] that fetches the bytes of one address (`ureq` on Linux and macOS, WinHTTP on
//! Windows, with the system proxy and certificates).
//!
//! A transport also keeps the rules of the connection: it follows redirects only as far as its
//! platform allows (never from `https` to plain `http`) and never reads without a time limit.

use std::fs::OpenOptions;
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{RecvTimeoutError, SyncSender, sync_channel};
use std::time::{Duration, Instant, SystemTime};

pub use crate::common::resume::{Resume, part_path, resume_decision};
pub use crate::common::util::decode_hex_32;
use sha2::{Digest, Sha256};

#[cfg(feature = "https-download")]
mod ureq_transport;
#[cfg(feature = "https-download")]
pub use ureq_transport::{UreqTransport, fetch_verified};

/// Why [`fetch_verified_with`] did not leave a file behind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    Cancelled,
    /// The connection or the server failed, or the bytes stopped before the end (the partial
    /// file is kept for the next try).
    Network(String),
    /// The disk refused the file.
    Disk(String),
    /// What arrived has the wrong size or hash.
    Corrupt,
}

/// The `Disk` text of a download that found its partial file in use by another one.
const BUSY: &str = "the file is being downloaded by another run";
/// No byte for this long: the connection is dead.
pub const STALL: Duration = Duration::from_secs(60);

/// Where a [`Transport`] puts what it receives.
pub trait Sink {
    /// The answer to the request: its status, `Content-Range` and `Content-Length`. Redirects are
    /// the transport's business; this is the final answer. `false` means stop: the transport ends
    /// without an error, the download already knows why.
    fn answer(
        &mut self,
        status: u16,
        content_range: Option<&str>,
        content_length: Option<u64>,
    ) -> bool;
    /// The next bytes of the body. `false` means stop, as above (cancelled, or too many bytes).
    fn data(&mut self, bytes: &[u8]) -> bool;
}

/// One platform's way of fetching an address, over a connection it opens for the call.
pub trait Transport: Send + Sync + 'static {
    /// GETs `url` (with `Range: bytes=<from>-` when `range_from` is set), calls `sink.answer` once
    /// and then `sink.data` for each block, and returns when the body is complete, the sink asked
    /// to stop (`Ok`) or the connection failed (the text of the failure). It must give up on its
    /// own after a stretch without data: it runs on a thread that nobody can interrupt.
    fn get(&self, url: &str, range_from: Option<u64>, sink: &mut dyn Sink) -> Result<(), String>;
}

enum Piece {
    /// What the answer to the (ranged) request means; always the first piece.
    Mode(Resume),
    Data(Vec<u8>),
    End,
    Failed(FetchError),
}

/// Judges the answer and hands the body to the download over a channel.
struct ChannelSink<'a> {
    tx: &'a SyncSender<Piece>,
    /// `(offset, pinned size)` of a resumed request.
    range: Option<(u64, u64)>,
    size: u64,
}

impl ChannelSink<'_> {
    fn fail(&self, e: FetchError) -> bool {
        let _ = self.tx.send(Piece::Failed(e));
        false
    }
}

impl Sink for ChannelSink<'_> {
    fn answer(
        &mut self,
        status: u16,
        content_range: Option<&str>,
        content_length: Option<u64>,
    ) -> bool {
        let mode = match self.range {
            None if status == 200 => Resume::FromStart,
            None => return self.fail(FetchError::Network(format!("status {status}"))),
            Some((offset, total)) if matches!(status, 200 | 206 | 416) => {
                resume_decision(offset, status, content_range, total)
            }
            Some(_) => return self.fail(FetchError::Network(format!("status {status}"))),
        };
        if mode != Resume::Refetch {
            // The pinned size is the size of the file: a body announced with another length than
            // what is still missing is the wrong file, refused before a byte of it is written.
            let kept = if mode == Resume::Append {
                self.range.map_or(0, |(offset, _)| offset)
            } else {
                0
            };
            if content_length.is_some_and(|len| len != self.size.saturating_sub(kept)) {
                // On a resumed request the answer may come from a captive portal or a changed
                // file: the kept bytes are not at fault, so they stay for the next try.
                return self.fail(if self.range.is_some() {
                    FetchError::Network("the answer has the wrong length".into())
                } else {
                    FetchError::Corrupt
                });
            }
        }
        self.tx.send(Piece::Mode(mode)).is_ok() && mode != Resume::Refetch
    }

    fn data(&mut self, bytes: &[u8]) -> bool {
        self.tx.send(Piece::Data(bytes.to_vec())).is_ok()
    }
}

/// The SHA-256 of a file, read in pieces.
pub fn sha256_file(path: &Path) -> std::io::Result<[u8; 32]> {
    sha256_reader(&mut std::fs::File::open(path)?)
}

/// The SHA-256 of what `file` holds from its start. On Windows the partial file is locked while
/// it is written and a second handle could not read it, so it is hashed through the one that holds
/// the lock.
fn sha256_reader(file: &mut std::fs::File) -> std::io::Result<[u8; 32]> {
    use std::io::Read;
    file.seek(SeekFrom::Start(0))?;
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

/// Whether `url` may be fetched: `https` only. Plain `http` to this PC is accepted in debug builds
/// and tests, for the local test servers and the debug update feed; a release build never speaks
/// plain `http` for a download.
pub fn check_url(url: &str) -> Result<(), String> {
    let parsed = crate::common::http::parse_url(url).ok_or("not a usable address")?;
    if parsed.https {
        return Ok(());
    }
    let loopback = matches!(parsed.host.as_str(), "127.0.0.1" | "localhost" | "::1");
    if loopback && cfg!(any(test, debug_assertions)) {
        Ok(())
    } else {
        Err("only https addresses are downloaded".into())
    }
}

/// The address a redirect from `current` to `location` leads to; only `https` is allowed, whatever
/// the first address was. Every transport follows redirects through this rule, by hand.
pub fn redirect_target(current: &str, location: &str) -> Result<String, String> {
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
    if absolute.starts_with("https://") && crate::common::http::parse_url(&absolute).is_some() {
        Ok(absolute)
    } else {
        Err("redirect to an address that is not https".into())
    }
}

/// Redirects a transport follows before giving up.
pub const MAX_REDIRECTS: usize = 5;

/// What the length of the finished file says: a file shorter than the pinned size was cut off (a
/// network failure, the bytes are kept for the next try), a longer one is wrong.
fn check_length(on_disk: u64, size: u64) -> Result<(), FetchError> {
    match on_disk.cmp(&size) {
        std::cmp::Ordering::Less => Err(FetchError::Network(format!(
            "truncated response: {on_disk} of {size} bytes"
        ))),
        std::cmp::Ordering::Equal => Ok(()),
        std::cmp::Ordering::Greater => Err(FetchError::Corrupt),
    }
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

/// Downloads `url` to `dest` with `transport` through the partial file next to it (named after the
/// file's hash, see [`part_path`]), then checks its size and SHA-256 (lowercase hex) before renaming it
/// into place. `progress(bytes so far)` returning false cancels; it is also called while no data
/// arrives, so a cancel is seen within a fraction of a second.
///
/// The partial file is kept when the transfer is interrupted (`Network`, `Cancelled`) and the next call
/// continues it with `Range: bytes=<length>-` when the server answers `206` for exactly those bytes
/// (see [`resume_decision`]); any other answer starts again from the first byte. A partial file of
/// another pinned file (another hash) is never continued: it has another name. The hash is computed
/// while the bytes arrive, unless the download was resumed: then the whole file, the kept bytes
/// included, is hashed before the rename. On `Corrupt` and `Disk` the partial file is removed. A
/// partial file is locked while it is written: a second download of the same target at the same time
/// fails with `Disk`.
pub fn fetch_verified_with(
    transport: &Arc<dyn Transport>,
    url: &str,
    dest: &Path,
    size: u64,
    sha256: &str,
    progress: &mut dyn FnMut(u64) -> bool,
) -> Result<(), FetchError> {
    let expected = decode_hex_32(sha256).ok_or(FetchError::Corrupt)?;
    check_url(url).map_err(FetchError::Network)?;
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir).map_err(|e| FetchError::Disk(e.to_string()))?;
    }
    let part = part_path(dest, &expected);
    let result = (|| {
        let mut file = OpenOptions::new()
            .create(true)
            .read(true)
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
            // A file system without locks: go on without.
            Err(std::fs::TryLockError::Error(_)) => {}
        }
        let mut offset = file
            .metadata()
            .map_err(|e| FetchError::Disk(e.to_string()))?
            .len();
        if offset > size {
            file.set_len(0)
                .map_err(|e| FetchError::Disk(e.to_string()))?;
            offset = 0;
        }
        let mut resumed = offset > 0;
        let mut hasher = Sha256::new();
        let mut done = offset;
        if offset == size && size > 0 {
            // Everything was downloaded before: only the check is left.
        } else {
            let mut asked = offset;
            loop {
                let (tx, rx) = sync_channel(8);
                let (transport, url) = (Arc::clone(transport), url.to_string());
                let range = (asked > 0).then_some((asked, size));
                std::thread::Builder::new()
                    .name("lanterna-download".into())
                    .spawn(move || {
                        let mut sink = ChannelSink {
                            tx: &tx,
                            range,
                            size,
                        };
                        let result = transport.get(&url, range.map(|(from, _)| from), &mut sink);
                        let _ = tx.send(match result {
                            Ok(()) => Piece::End,
                            Err(e) => Piece::Failed(FetchError::Network(e)),
                        });
                    })
                    .map_err(|e| FetchError::Network(e.to_string()))?;
                let mut mode = None;
                let (mut last_data, mut ended) = (Instant::now(), false);
                while !ended {
                    match rx.recv_timeout(Duration::from_millis(100)) {
                        Ok(Piece::Mode(m)) => {
                            mode = Some(m);
                            match m {
                                Resume::Append => {
                                    file.seek(SeekFrom::Start(asked))
                                        .map_err(|e| FetchError::Disk(e.to_string()))?;
                                    resumed = true;
                                    done = asked;
                                }
                                Resume::FromStart => {
                                    file.set_len(0)
                                        .and_then(|()| file.seek(SeekFrom::Start(0)).map(|_| ()))
                                        .map_err(|e| FetchError::Disk(e.to_string()))?;
                                    resumed = false;
                                    done = 0;
                                    hasher = Sha256::new();
                                }
                                Resume::Refetch => {}
                            }
                        }
                        Ok(Piece::Data(bytes)) => {
                            done += bytes.len() as u64;
                            if done > size {
                                return Err(FetchError::Corrupt);
                            }
                            if !resumed {
                                hasher.update(&bytes);
                            }
                            file.write_all(&bytes)
                                .map_err(|e| FetchError::Disk(format!("write failed: {e}")))?;
                            last_data = Instant::now();
                            if !progress(done) {
                                return Err(FetchError::Cancelled);
                            }
                        }
                        Ok(Piece::End) => ended = true,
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
                if mode == Some(Resume::Refetch) {
                    if asked == 0 {
                        return Err(FetchError::Network("unexpected answer".into()));
                    }
                    // The kept bytes cannot be continued: once more from the first byte.
                    file.set_len(0)
                        .map_err(|e| FetchError::Disk(e.to_string()))?;
                    (asked, offset, done, resumed) = (0, 0, 0, false);
                    hasher = Sha256::new();
                    continue;
                }
                break;
            }
        }
        file.flush().map_err(|e| FetchError::Disk(e.to_string()))?;
        // On disk before the rename publishes it: after a power cut a file of the right size must
        // not hold zero-filled blocks.
        file.sync_all()
            .map_err(|e| FetchError::Disk(e.to_string()))?;
        check_length(done, size)?;
        let hash = if resumed {
            // The kept bytes were not seen by this run: hash the whole file.
            sha256_reader(&mut file).map_err(|e| FetchError::Disk(e.to_string()))?
        } else {
            hasher.finalize().into()
        };
        if hash != expected {
            return Err(FetchError::Corrupt);
        }
        // Hashing a large file takes a while: a cancellation that came meanwhile must not publish it.
        if !progress(done) {
            return Err(FetchError::Cancelled);
        }
        drop(file);
        std::fs::rename(&part, dest).map_err(|e| FetchError::Disk(e.to_string()))
    })();
    // An interrupted transfer keeps its bytes for the next try, unless there are none; a busy file
    // is another download's.
    if matches!(&result, Err(FetchError::Corrupt))
        || matches!(&result, Err(FetchError::Disk(m)) if m != BUSY)
        || (matches!(&result, Err(FetchError::Network(_)))
            && std::fs::metadata(&part).is_ok_and(|m| m.len() == 0))
    {
        let _ = std::fs::remove_file(&part);
    }
    result
}

#[cfg(test)]
mod fake_tests;
#[cfg(all(test, feature = "https-download"))]
mod tests;
