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

#[test]
fn a_protocol_relative_redirect_keeps_https_and_changes_the_host() {
    assert_eq!(
        redirect_target("https://a.example/x", "//cdn.example/y").unwrap(),
        "https://cdn.example/y"
    );
}
