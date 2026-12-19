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
    // Wrong size: the hash would not even matter.
    let (url, server) = serve(b"hello world".to_vec());
    assert_eq!(
        fetch_verified(&url, "test", &dest, 12, HELLO_SHA, &mut |_| true),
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
fn fetch_verified_does_not_publish_a_file_cancelled_while_it_was_hashed() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("hello.bin");
    let (url, server) = serve(b"hello world".to_vec());
    // The last chunk is accepted; the question asked once the hash matched is answered "stop".
    let mut at_full_size = 0;
    let result = fetch_verified(&url, "test", &dest, 11, HELLO_SHA, &mut |done| {
        if done == 11 {
            at_full_size += 1;
        }
        at_full_size < 2
    });
    server.join().unwrap();
    assert_eq!(result, Err(FetchError::Cancelled));
    assert_eq!(at_full_size, 2);
    assert_eq!(
        std::fs::read_dir(dir.path()).unwrap().count(),
        0,
        "neither the file nor a part is left"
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
fn every_download_has_a_part_file_of_its_own() {
    let dest = Path::new("C:/m/model.gguf");
    let (a, b) = (unique_part(dest), unique_part(dest));
    assert_ne!(a, b);
    assert!(
        a.to_string_lossy().starts_with("C:/m/model.gguf.")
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
        std::fs::read_dir(dir.path()).unwrap().count(),
        0,
        "the partial file is gone"
    );
}
