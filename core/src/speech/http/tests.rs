use super::test_server::*;
use super::*;

const T: Duration = Duration::from_secs(5);

#[test]
fn get_with_content_length() {
    let (port, server) = serve_once(ok_json("{\"a\":1}"));
    let r = http_get(port, "/health", &[("X-Test", "1")], T).unwrap();
    assert_eq!((r.status, r.body.as_slice()), (200, &b"{\"a\":1}"[..]));
    assert_eq!(r.header("Content-Type"), Some("application/json"));
    let req = String::from_utf8(server.join().unwrap()).unwrap();
    assert!(req.starts_with("GET /health HTTP/1.1\r\nHost: 127.0.0.1:"));
    assert!(req.contains("X-Test: 1\r\n") && req.contains("Connection: close"));
}

#[test]
fn chunked_response_with_extension_and_trailer() {
    let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5;x=y\r\nhello\r\n6\r\n world\r\n0\r\nTrailer: t\r\n\r\n".to_vec();
    let (port, _s) = serve_once(raw);
    assert_eq!(http_get(port, "/", &[], T).unwrap().body, b"hello world");
}

#[test]
fn body_until_close_and_no_body_statuses() {
    let (port, _s) = serve_once(b"HTTP/1.0 200 OK\r\n\r\nrest of it".to_vec());
    assert_eq!(http_get(port, "/", &[], T).unwrap().body, b"rest of it");
    let (port, _s) = serve_once(b"HTTP/1.1 204 No Content\r\n\r\n".to_vec());
    let r = http_get(port, "/", &[], T).unwrap();
    assert!(r.is_success() && r.body.is_empty());
}

#[test]
fn error_status_carries_the_body() {
    let (port, _s) = serve_once(
        b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 7\r\n\r\nloading".to_vec(),
    );
    let err = http_get(port, "/", &[], T)
        .unwrap()
        .error_for_status()
        .unwrap_err();
    assert_eq!(
        err,
        SpeechError::Status {
            code: 503,
            body: "loading".into()
        }
    );
}

#[test]
fn post_json_sends_headers_and_body() {
    let (port, server) = serve_once(ok_json("{}"));
    http_post_json(
        port,
        "/v1/x",
        &[("Authorization", "Bearer k")],
        b"{\"q\":1}",
        T,
    )
    .unwrap();
    let req = String::from_utf8(server.join().unwrap()).unwrap();
    assert!(req.starts_with("POST /v1/x HTTP/1.1\r\n"));
    assert!(
        req.contains("Content-Type: application/json\r\n")
            && req.contains("Authorization: Bearer k\r\n")
    );
    assert!(req.contains("Content-Length: 7\r\n") && req.ends_with("\r\n\r\n{\"q\":1}"));
}

#[test]
fn post_multipart_builds_parts() {
    let (port, server) = serve_once(ok_json("{}"));
    let fields = [
        Field {
            name: "file",
            filename: Some("a.wav"),
            content_type: Some("audio/wav"),
            data: b"RIFFdata",
        },
        Field::text("temperature", "0.0"),
    ];
    http_post_multipart(port, "/inference", &[], &fields, T).unwrap();
    let req = String::from_utf8(server.join().unwrap()).unwrap();
    let boundary = req
        .split("boundary=")
        .nth(1)
        .unwrap()
        .split("\r\n")
        .next()
        .unwrap()
        .to_string();
    assert!(req.contains(&format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.wav\"\r\nContent-Type: audio/wav\r\n\r\nRIFFdata\r\n")));
    assert!(req.contains("name=\"temperature\"\r\n\r\n0.0\r\n"));
    assert!(req.ends_with(&format!("--{boundary}--\r\n")));
}

#[test]
fn oversized_headers_and_garbage_are_refused() {
    let mut raw = b"HTTP/1.1 200 OK\r\nX-Big: ".to_vec();
    raw.extend(std::iter::repeat_n(b'a', MAX_HEADER_BYTES));
    raw.extend_from_slice(b"\r\n\r\n");
    let (port, _s) = serve_once(raw);
    assert_eq!(
        http_get(port, "/", &[], T).unwrap_err(),
        SpeechError::Http("header too large".into())
    );
    let (port, _s) = serve_once(b"garbage\r\n\r\n".to_vec());
    assert!(matches!(
        http_get(port, "/", &[], T),
        Err(SpeechError::Http(_))
    ));
    let (port, _s) = serve_once(b"HTTP/1.1 200 OK\r\nContent-Length: 50\r\n\r\nshort".to_vec());
    assert!(matches!(
        http_get(port, "/", &[], T),
        Err(SpeechError::Http(_))
    ));
    let (port, _s) = serve_once(b"HTTP/1.1 200 OK\r\nContent-Length: 999999999\r\n\r\n".to_vec());
    assert!(matches!(
        http_get(port, "/", &[], T),
        Err(SpeechError::Http(_))
    ));
}

#[test]
fn a_silent_server_times_out_and_a_closed_port_is_an_io_error() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let started = Instant::now();
    assert_eq!(
        http_get(port, "/", &[], Duration::from_millis(300)).unwrap_err(),
        SpeechError::Timeout
    );
    assert!(started.elapsed() < Duration::from_secs(3));
    drop(listener);
    assert!(matches!(
        http_get(port, "/", &[], T),
        Err(SpeechError::Io(_))
    ));
}

#[test]
fn url_parsing() {
    let u = parse_url("http://127.0.0.1:8080/v1").unwrap();
    assert_eq!(
        (u.https, u.host.as_str(), u.port, u.path.as_str()),
        (false, "127.0.0.1", 8080, "/v1")
    );
    let u = parse_url("https://api.example.com").unwrap();
    assert_eq!((u.https, u.port, u.path.as_str()), (true, 443, "/"));
    assert_eq!(parse_url("http://[::1]:9/x?y=1#z").unwrap().host, "::1");
    assert_eq!(parse_url("http://localhost?x=1").unwrap().path, "/?x=1");
    for bad in [
        "ftp://x",
        "localhost:80",
        "http://",
        "http://u:p@h/",
        "http://h:0/",
        "http://h:x/",
    ] {
        assert!(parse_url(bad).is_none(), "{bad}");
    }
    assert!(
        is_loopback_host("LocalHost")
            && is_loopback_host("127.0.0.1")
            && !is_loopback_host("10.0.0.1")
    );
}

#[test]
fn a_logged_url_has_no_credentials_query_or_fragment() {
    assert_eq!(
        safe_url("https://user:pass@api.example.com:8443/v1/chat?key=sk-1&x=2#frag"),
        "https://api.example.com:8443/v1/chat"
    );
    assert_eq!(
        safe_url(" http://127.0.0.1:11434/v1 "),
        "http://127.0.0.1:11434/v1"
    );
    assert_eq!(safe_url("https://host?token=abc"), "https://host");
    assert_eq!(safe_url("https://a@b@host/x"), "https://host/x");
    assert_eq!(safe_url("not a url?secret"), "not a url");
}

#[test]
fn a_huge_chunk_size_after_data_is_refused_not_wrapped() {
    // The second chunk's size added to what is already read would overflow a plain addition.
    let raw =
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1\r\na\r\nffffffffffffffff\r\n";
    let result = read_response(&mut std::io::Cursor::new(&raw[..]));
    assert_eq!(
        result.unwrap_err(),
        SpeechError::Http("body too large".into())
    );
    let raw = b"HTTP/1.1 200 OK\r\nContent-Length: 18446744073709551615\r\n\r\n";
    let result = read_response(&mut std::io::Cursor::new(&raw[..]));
    assert_eq!(
        result.unwrap_err(),
        SpeechError::Http("body too large".into())
    );
}
