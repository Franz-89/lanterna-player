//! Downloads one pinned file: through a partial file, with progress and cancellation, then the
//! size and SHA-256 are checked before the file is renamed into place. Redirects are followed
//! only to `https` addresses (GitHub and Hugging Face send the files from their CDNs).

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, SyncSender, sync_channel};
use std::time::{Duration, Instant, SystemTime};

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

pub fn decode_hex_32(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 || !hex.is_ascii() {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// The address a redirect from `current` to `location` leads to; only `https` is allowed, whatever
/// the first address was.
fn redirect_target(current: &str, location: &str) -> Result<String, FetchError> {
    let absolute = if location.starts_with('/') {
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

/// The SHA-256 of a file, read in pieces (a model is gigabytes).
pub fn sha256_file(path: &Path) -> std::io::Result<[u8; 32]> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().into())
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
mod tests {
    use super::*;

    /// Serves `body` once on a local port.
    fn serve(body: Vec<u8>) -> (String, std::thread::JoinHandle<()>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!(
            "http://127.0.0.1:{}/file.bin",
            listener.local_addr().unwrap().port()
        );
        let handle = std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let mut request = [0u8; 2048];
            let _ = stream.read(&mut request);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        });
        (url, handle)
    }

    #[test]
    fn a_body_that_stalls_ends_the_download_thread_by_itself() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!(
            "http://127.0.0.1:{}/x",
            listener.local_addr().unwrap().port()
        );
        let server = std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let mut request = [0u8; 2048];
            let _ = stream.read(&mut request);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nab");
            // Headers and two bytes, then silence: the socket stays open.
            std::thread::sleep(Duration::from_secs(4));
        });
        let (tx, rx) = sync_channel(8);
        let began = Instant::now();
        let reader =
            std::thread::spawn(move || read_body(&url, "test", Duration::from_millis(300), &tx));
        // Nobody reads the channel after the first piece, as when a download was cancelled.
        let _ = rx.recv_timeout(Duration::from_secs(2));
        reader.join().unwrap();
        assert!(
            began.elapsed() < Duration::from_secs(3),
            "the thread waited for the server"
        );
        drop(rx);
        let _ = server.join();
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
        assert_eq!(
            std::fs::read_dir(dest.parent().unwrap()).unwrap().count(),
            1,
            "no part file is left"
        );
    }

    #[test]
    fn fetch_verified_rejects_wrong_content_and_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("hello.bin");
        let (url, server) = serve(b"hello there".to_vec());
        assert_eq!(
            fetch_verified(&url, "test", &dest, 11, HELLO_SHA, &mut |_| true),
            Err(FetchError::Corrupt)
        );
        server.join().unwrap();
        // Wrong size: the hash would not even matter.
        let (url, server) = serve(b"hello world".to_vec());
        assert_eq!(
            fetch_verified(&url, "test", &dest, 12, HELLO_SHA, &mut |_| true),
            Err(FetchError::Corrupt)
        );
        server.join().unwrap();
        let (url, server) = serve(b"hello world".to_vec());
        assert_eq!(
            fetch_verified(&url, "test", &dest, 5, HELLO_SHA, &mut |_| true),
            Err(FetchError::Corrupt)
        );
        server.join().unwrap();
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            0,
            "no part file, no destination"
        );
        assert_eq!(
            fetch_verified("http://127.0.0.1:1/x", "test", &dest, 11, "zz", &mut |_| {
                true
            }),
            Err(FetchError::Corrupt)
        );
    }

    #[test]
    fn fetch_verified_can_be_cancelled_and_reports_a_dead_server() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("hello.bin");
        let (url, server) = serve(b"hello world".to_vec());
        assert_eq!(
            fetch_verified(&url, "test", &dest, 11, HELLO_SHA, &mut |_| false),
            Err(FetchError::Cancelled)
        );
        server.join().unwrap();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        let free = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let result = fetch_verified(
            &format!("http://127.0.0.1:{free}/x"),
            "test",
            &dest,
            11,
            HELLO_SHA,
            &mut |_| true,
        );
        assert!(matches!(result, Err(FetchError::Network(_))), "{result:?}");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_response_cut_short_is_a_network_error_not_a_corrupt_file() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!(
            "http://127.0.0.1:{}/file.bin",
            listener.local_addr().unwrap().port()
        );
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 2048];
            let _ = stream.read(&mut request);
            // Announces 100 bytes, sends 11 and hangs up.
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\nhello world",
            );
        });
        let dir = tempfile::tempdir().unwrap();
        let result = fetch_verified(
            &url,
            "test",
            &dir.path().join("a.bin"),
            100,
            HELLO_SHA,
            &mut |_| true,
        );
        server.join().unwrap();
        assert!(matches!(result, Err(FetchError::Network(_))), "{result:?}");
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            0,
            "the partial file is gone"
        );
    }

    #[test]
    fn a_server_that_never_answers_is_left_when_the_download_is_cancelled() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!(
            "http://127.0.0.1:{}/file.bin",
            listener.local_addr().unwrap().port()
        );
        let dir = tempfile::tempdir().unwrap();
        let mut calls = 0;
        let began = Instant::now();
        let result = fetch_verified(
            &url,
            "test",
            &dir.path().join("a.bin"),
            11,
            HELLO_SHA,
            &mut |_| {
                calls += 1;
                calls < 3
            },
        );
        assert_eq!(result, Err(FetchError::Cancelled));
        assert!(began.elapsed() < Duration::from_secs(5));
        drop(listener);
    }

    #[test]
    fn a_redirect_goes_only_to_https() {
        let from = "https://github.com/x/releases/download/a.tar.gz";
        assert_eq!(
            redirect_target(from, "https://objects.example.com/a?x=1").unwrap(),
            "https://objects.example.com/a?x=1"
        );
        assert_eq!(
            redirect_target(from, "/other/path").unwrap(),
            "https://github.com/other/path"
        );
        assert!(matches!(
            redirect_target(from, "http://evil.example/a"),
            Err(FetchError::Network(_))
        ));
        assert!(
            matches!(
                redirect_target("http://127.0.0.1:9/a", "/b"),
                Err(FetchError::Network(_))
            ),
            "a relative one keeps the scheme"
        );
        assert!(matches!(
            redirect_target(from, "ftp://x/a"),
            Err(FetchError::Network(_))
        ));
    }

    #[test]
    fn a_redirect_to_plain_http_is_refused_by_the_download() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!(
            "http://127.0.0.1:{}/file.bin",
            listener.local_addr().unwrap().port()
        );
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 2048];
            let _ = stream.read(&mut request);
            let _ = stream.write_all(b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/x\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        });
        let dir = tempfile::tempdir().unwrap();
        let result = fetch_verified(
            &url,
            "test",
            &dir.path().join("a.bin"),
            11,
            HELLO_SHA,
            &mut |_| true,
        );
        server.join().unwrap();
        assert!(
            matches!(&result, Err(FetchError::Network(text)) if text.contains("https")),
            "{result:?}"
        );
    }

    #[test]
    fn hashes_decode_only_when_they_are_64_hex_digits() {
        assert!(decode_hex_32(HELLO_SHA).is_some());
        assert!(decode_hex_32("zz").is_none() && decode_hex_32("").is_none());
        assert!(decode_hex_32(&"g".repeat(64)).is_none());
    }

    #[test]
    fn every_download_has_a_part_file_of_its_own() {
        let dest = Path::new("/m/model.gguf");
        let (a, b) = (unique_part(dest), unique_part(dest));
        assert_ne!(a, b);
        assert!(
            a.to_string_lossy().starts_with("/m/model.gguf.")
                && a.extension().is_some_and(|e| e == "part")
        );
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
        File::options()
            .write(true)
            .open(&old)
            .unwrap()
            .set_modified(two_days_ago)
            .unwrap();
        File::options()
            .write(true)
            .open(&model)
            .unwrap()
            .set_modified(two_days_ago)
            .unwrap();
        assert_eq!(
            remove_stale_parts(dir.path(), Duration::from_secs(86_400)),
            1
        );
        assert!(!old.exists() && fresh.exists() && model.exists());
        assert_eq!(
            remove_stale_parts(&dir.path().join("missing"), Duration::from_secs(1)),
            0
        );
    }
}
