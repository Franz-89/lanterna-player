use super::ureq_transport::redirect_target;
use super::*;
use std::fs::File;
use std::io::{Read, Write};

/// The partial file of the "hello world" download.
fn part_path(dest: &Path) -> std::path::PathBuf {
    crate::common::resume::part_path(dest, &decode_hex_32(HELLO_SHA).unwrap())
}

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
    // A sink that takes everything: nobody cancels, only the stall limit can end the call.
    struct Takes;
    impl Sink for Takes {
        fn answer(&mut self, _: u16, _: Option<&str>, _: Option<u64>) -> bool {
            true
        }
        fn data(&mut self, _: &[u8]) -> bool {
            true
        }
    }
    let transport = UreqTransport {
        version: "test".into(),
        stall: Duration::from_millis(300),
    };
    let began = Instant::now();
    let result = transport.get(&url, None, &mut Takes);
    assert!(result.is_err(), "{result:?}");
    assert!(
        began.elapsed() < Duration::from_secs(3),
        "the call waited for the server"
    );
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
    assert!(
        !dest.exists(),
        "a cancelled download may keep its partial file, never the target"
    );
    let _ = std::fs::remove_file(part_path(&dest));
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
    assert!(!dest.exists());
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
        std::fs::read(part_path(&dir.path().join("a.bin"))).unwrap(),
        b"hello world",
        "the bytes that arrived are kept for the next try"
    );
    assert!(!dir.path().join("a.bin").exists());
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
        Err(_)
    ));
    assert!(
        matches!(
            redirect_target("http://127.0.0.1:9/a", "/b"),
            Err(_)
        ),
        "a relative one keeps the scheme"
    );
    assert!(matches!(
        redirect_target(from, "ftp://x/a"),
        Err(_)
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
fn a_stale_part_file_is_removed_and_a_fresh_one_or_a_model_is_not() {
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("whisper");
    std::fs::create_dir_all(&sub).unwrap();
    let old = sub.join("a.bin.part");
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

#[test]
fn a_protocol_relative_redirect_keeps_https_and_changes_the_host() {
    assert_eq!(
        redirect_target("https://a.example/x", "//cdn.example/y").unwrap(),
        "https://cdn.example/y"
    );
}

/// Serves `body` for every connection until `requests` were answered; honours `Range` as `mode` says.
/// Returns the url and what the requests asked (the `Range` header of each, if any).
#[derive(Clone, Copy)]
enum Server {
    /// 206 with a right Content-Range.
    Ranges,
    /// 200 with the whole body whatever was asked.
    IgnoresRange,
    /// 206 starting at the wrong byte.
    WrongRange,
}

fn serve_ranges(
    body: Vec<u8>,
    mode: Server,
    requests: usize,
) -> (String, std::thread::JoinHandle<Vec<Option<String>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://127.0.0.1:{}/file.bin",
        listener.local_addr().unwrap().port()
    );
    let handle = std::thread::spawn(move || {
        let mut asked = Vec::new();
        for _ in 0..requests {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap();
            let text = String::from_utf8_lossy(&buf[..n]).to_string();
            let range = text
                .lines()
                .find_map(|l| l.strip_prefix("range: ").or(l.strip_prefix("Range: ")))
                .map(str::to_string);
            let from = range
                .as_deref()
                .and_then(|r| r.strip_prefix("bytes="))
                .and_then(|r| r.trim_end_matches('-').parse::<usize>().ok());
            let total = body.len();
            let (head, data) = match (from, mode) {
                (Some(n), Server::Ranges) => (
                    format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {n}-{}/{total}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        total - 1,
                        total - n
                    ),
                    body[n..].to_vec(),
                ),
                (Some(n), Server::WrongRange) => (
                    format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-{}/{total}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        total - n - 1,
                        total - n
                    ),
                    body[..total - n].to_vec(),
                ),
                _ => (
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
                    ),
                    body.clone(),
                ),
            };
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&data);
            asked.push(range);
        }
        asked
    });
    (url, handle)
}

fn fetch(url: &str, dest: &Path, sha: &str, size: u64) -> Result<(), FetchError> {
    fetch_verified(url, "test", dest, size, sha, &mut |_| true)
}

fn with_kept_part(prefix: &[u8]) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("hello.bin");
    std::fs::write(part_path(&dest), prefix).unwrap();
    (dir, dest)
}

#[test]
fn a_kept_partial_file_is_continued_with_a_range_and_the_whole_file_is_hashed() {
    let (_dir, dest) = with_kept_part(b"hello");
    let (url, server) = serve_ranges(b"hello world".to_vec(), Server::Ranges, 1);
    assert_eq!(fetch(&url, &dest, HELLO_SHA, 11), Ok(()));
    assert_eq!(server.join().unwrap(), [Some("bytes=5-".to_string())]);
    assert_eq!(std::fs::read(&dest).unwrap(), b"hello world");
    assert!(!part_path(&dest).exists());
}

#[test]
fn a_kept_prefix_that_is_not_the_files_start_fails_the_hash_and_is_removed() {
    let (_dir, dest) = with_kept_part(b"HELLO");
    let (url, server) = serve_ranges(b"hello world".to_vec(), Server::Ranges, 1);
    assert_eq!(fetch(&url, &dest, HELLO_SHA, 11), Err(FetchError::Corrupt));
    server.join().unwrap();
    assert!(!dest.exists() && !part_path(&dest).exists());
}

#[test]
fn a_server_that_ignores_the_range_makes_the_download_start_again() {
    let (_dir, dest) = with_kept_part(b"hello");
    let (url, server) = serve_ranges(b"hello world".to_vec(), Server::IgnoresRange, 1);
    assert_eq!(fetch(&url, &dest, HELLO_SHA, 11), Ok(()));
    assert_eq!(server.join().unwrap().len(), 1);
    assert_eq!(std::fs::read(&dest).unwrap(), b"hello world");
}

#[test]
fn a_content_range_for_other_bytes_makes_the_download_ask_again_without_a_range() {
    let (_dir, dest) = with_kept_part(b"hello");
    let (url, server) = serve_ranges(b"hello world".to_vec(), Server::WrongRange, 2);
    assert_eq!(fetch(&url, &dest, HELLO_SHA, 11), Ok(()));
    assert_eq!(server.join().unwrap(), [Some("bytes=5-".to_string()), None]);
    assert_eq!(std::fs::read(&dest).unwrap(), b"hello world");
}

#[test]
fn a_partial_file_longer_than_the_file_is_dropped_and_a_complete_one_is_only_checked() {
    let (_dir, dest) = with_kept_part(b"hello world and more");
    let (url, server) = serve_ranges(b"hello world".to_vec(), Server::Ranges, 1);
    assert_eq!(fetch(&url, &dest, HELLO_SHA, 11), Ok(()));
    assert_eq!(server.join().unwrap(), [None]);
    // Complete already: no request at all.
    let (_dir, dest) = with_kept_part(b"hello world");
    assert_eq!(fetch("http://127.0.0.1:1/x", &dest, HELLO_SHA, 11), Ok(()));
    assert_eq!(std::fs::read(&dest).unwrap(), b"hello world");
}

#[test]
fn a_download_cut_in_half_is_continued_by_the_next_call() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://127.0.0.1:{}/file.bin",
        listener.local_addr().unwrap().port()
    );
    let server = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        let mut buf = [0u8; 2048];
        let _ = s.read(&mut buf);
        let _ =
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\nConnection: close\r\n\r\nhello");
        drop(s);
        let (mut s, _) = listener.accept().unwrap();
        let n = s.read(&mut buf).unwrap();
        assert!(
            String::from_utf8_lossy(&buf[..n])
                .to_lowercase()
                .contains("range: bytes=5-")
        );
        let _ = s.write_all(
            b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 5-10/11\r\nContent-Length: 6\r\nConnection: close\r\n\r\n world",
        );
    });
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("hello.bin");
    let first = fetch(&url, &dest, HELLO_SHA, 11);
    assert!(matches!(first, Err(FetchError::Network(_))), "{first:?}");
    assert_eq!(std::fs::read(part_path(&dest)).unwrap(), b"hello");
    assert_eq!(fetch(&url, &dest, HELLO_SHA, 11), Ok(()));
    server.join().unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), b"hello world");
}

#[test]
fn a_second_download_of_the_same_target_does_not_touch_the_partial_file() {
    let (_dir, dest) = with_kept_part(b"hello");
    let held = OpenOptions::new()
        .write(true)
        .open(part_path(&dest))
        .unwrap();
    held.try_lock().unwrap();
    let got = fetch("http://127.0.0.1:1/x", &dest, HELLO_SHA, 11);
    assert!(matches!(got, Err(FetchError::Disk(_))), "{got:?}");
    assert_eq!(std::fs::read(part_path(&dest)).unwrap(), b"hello");
}
