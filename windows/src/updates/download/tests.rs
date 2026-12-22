use super::*;
use std::path::PathBuf;

/// The partial file of the "hello world" download.
fn part_path(dest: &Path) -> PathBuf {
    lanterna_core::common::resume::part_path(dest, &decode_hex_32(HELLO_SHA).unwrap())
}
/// Serves `body` once on a local port, in the shape WinHTTP expects.
fn serve(body: Vec<u8>) -> (String, std::thread::JoinHandle<()>) {
    use std::io::Write;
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
        let _ = std::io::Read::read(&mut stream, &mut request);
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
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
    assert!(
        std::fs::read_dir(dir.path().join("sub"))
            .unwrap()
            .flatten()
            .all(|e| e.path().extension().is_none_or(|x| x != "part"))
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
    // More bytes than announced: the hash would not even matter.
    let (url, server) = serve(b"hello world!".to_vec());
    assert_eq!(
        fetch_verified(&url, "test", &dest, 11, HELLO_SHA, &mut |_| true),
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
    assert!(!dest.exists());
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
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn a_response_cut_short_is_a_network_error_not_a_corrupt_file() {
    use std::io::Write;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://127.0.0.1:{}/file.bin",
        listener.local_addr().unwrap().port()
    );
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0u8; 2048];
        let _ = std::io::Read::read(&mut stream, &mut request);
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
        "the bytes that came are kept for the next try"
    );
}

/// Serves `body`, honouring `Range: bytes=<n>-` with a 206 when `ranged` (else always the whole body
/// with a 200). Answers one request.
fn serve_ranged(body: Vec<u8>, ranged: bool) -> (String, std::thread::JoinHandle<()>) {
    use std::io::Write;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://127.0.0.1:{}/file.bin",
        listener.local_addr().unwrap().port()
    );
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0u8; 2048];
        let n = std::io::Read::read(&mut stream, &mut request).unwrap();
        let request = String::from_utf8_lossy(&request[..n]).to_string();
        let from = request
            .lines()
            .find_map(|l| l.strip_prefix("Range: bytes="))
            .and_then(|r| r.trim_end_matches('-').parse::<usize>().ok());
        let (head, rest) = match from {
            Some(from) if ranged => (
                format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {from}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len() - 1,
                    body.len(),
                    body.len() - from
                ),
                &body[from..],
            ),
            _ => (
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                ),
                &body[..],
            ),
        };
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(rest);
    });
    (url, handle)
}

#[test]
fn a_kept_partial_file_is_continued_with_a_range_request() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("hello.bin");
    std::fs::write(part_path(&dest), b"hello ").unwrap();
    let (url, server) = serve_ranged(b"hello world".to_vec(), true);
    let mut seen = Vec::new();
    let result = fetch_verified(&url, "test", &dest, 11, HELLO_SHA, &mut |done| {
        seen.push(done);
        true
    });
    server.join().unwrap();
    assert_eq!(result, Ok(()));
    assert_eq!(std::fs::read(&dest).unwrap(), b"hello world");
    assert!(!part_path(&dest).exists());
    assert!(
        seen.iter().all(|&d| d >= 6),
        "progress starts at the kept bytes: {seen:?}"
    );
}

#[test]
fn a_server_that_ignores_the_range_gives_the_file_from_the_start() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("hello.bin");
    std::fs::write(part_path(&dest), b"hello ").unwrap();
    let (url, server) = serve_ranged(b"hello world".to_vec(), false);
    assert_eq!(
        fetch_verified(&url, "test", &dest, 11, HELLO_SHA, &mut |_| true),
        Ok(())
    );
    server.join().unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), b"hello world");
}

#[test]
fn a_kept_partial_file_with_wrong_bytes_is_corrupt_and_removed() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("hello.bin");
    std::fs::write(part_path(&dest), b"HELLO ").unwrap();
    let (url, server) = serve_ranged(b"hello world".to_vec(), true);
    assert_eq!(
        fetch_verified(&url, "test", &dest, 11, HELLO_SHA, &mut |_| true),
        Err(FetchError::Corrupt)
    );
    server.join().unwrap();
    assert!(!dest.exists() && !part_path(&dest).exists());
}

#[test]
fn content_lengths_above_four_gigabytes_are_parsed() {
    assert_eq!(parse_content_length("5145531232"), Some(5_145_531_232));
    assert_eq!(parse_content_length(" 11 "), Some(11));
    assert_eq!(parse_content_length("abc"), None);
}

#[test]
fn a_location_of_three_thousand_characters_is_read_whole() {
    use std::io::Write;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://127.0.0.1:{}/file.bin",
        listener.local_addr().unwrap().port()
    );
    let location = format!("https://127.0.0.1:1/{}", "a".repeat(3000));
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0u8; 2048];
        let _ = std::io::Read::read(&mut stream, &mut request);
        let head = format!(
            "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        let _ = stream.write_all(head.as_bytes());
    });
    let dir = tempfile::tempdir().unwrap();
    let got = fetch_verified(
        &url,
        "test",
        &dir.path().join("a.bin"),
        11,
        HELLO_SHA,
        &mut |_| true,
    );
    server.join().unwrap();
    // The redirect was read and followed (to an address nobody serves): the failure is the
    // connection to it, not a missing location.
    match got {
        Err(FetchError::Network(m)) => assert!(!m.contains("without a location"), "{m}"),
        other => panic!("{other:?}"),
    }
}
