use super::*;
use std::io::Cursor;
use std::net::TcpListener;

const T: Duration = Duration::from_secs(5);

/// Serves one connection: reads the request head, then runs `reply` on the stream. Returns the
/// address and a handle that gives the request head back.
fn serve(
    reply: impl FnOnce(&mut TcpStream) + Send + 'static,
) -> (Url, std::thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = parse_url(&format!(
        "http://127.0.0.1:{}/x",
        listener.local_addr().unwrap().port()
    ))
    .unwrap();
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            if stream.read(&mut byte).unwrap_or(0) == 0 {
                break;
            }
            head.push(byte[0]);
        }
        reply(&mut stream);
        String::from_utf8_lossy(&head).into_owned()
    });
    (url, handle)
}

fn serve_raw(raw: &'static [u8]) -> Url {
    serve(move |s| {
        let _ = s.write_all(raw);
    })
    .0
}

fn get(url: &Url) -> Result<Response, HttpError> {
    request("GET", url, &[], &[], &Limits::new(T))
}

fn read(raw: &[u8], limits: &Limits) -> Result<Response, HttpError> {
    read_response(&mut Cursor::new(raw), limits, false)
}

#[test]
fn addresses_are_parsed() {
    let u = parse_url("http://192.168.1.5:1819/a/b?x=1").unwrap();
    assert_eq!(
        (u.https, u.host.as_str(), u.port, u.path.as_str()),
        (false, "192.168.1.5", 1819, "/a/b?x=1")
    );
    assert_eq!(parse_url("http://host").unwrap().path, "/");
    assert_eq!(parse_url("HTTP://host:80?q").unwrap().path, "/?q");
    let v6 = parse_url("http://[fe80::1]:8080/x").unwrap();
    assert_eq!((v6.host.as_str(), v6.port), ("fe80::1", 8080));
    assert_eq!(v6.host_header(), "[fe80::1]:8080");
    let u = parse_url("https://api.example.com").unwrap();
    assert_eq!((u.https, u.port, u.path.as_str()), (true, 443, "/"));
    assert_eq!(u.host_header(), "api.example.com");
    assert_eq!(parse_url("http://[::1]:9/x?y=1#z").unwrap().host, "::1");
    assert_eq!(parse_url(" http://h/p#frag ").unwrap().path, "/p");
    // The last colon splits the port (an IPv6 literal without brackets is not an address).
    assert_eq!(parse_url("http://host:81/").unwrap().port, 81);
}

#[test]
fn hostile_addresses_are_refused() {
    for bad in [
        "ftp://x",
        "localhost:80",
        "http://",
        "http:///path",
        "http://:80/",
        "http://u:p@h/",
        "http://u@h/",
        "http://h@evil.example/",
        "http://h:0/",
        "http://h:x/",
        "http://h:+80/",
        "http://h:-1/",
        "http://h:65536/",
        "http://h:/",
        "http://[::1/",
        "http://[::1]x/",
        "http://h/a b",
        "http://h/a\r\nHost: evil",
        "http://h\r\n/",
        "http://h/\0",
    ] {
        assert!(parse_url(bad).is_none(), "{bad:?}");
    }
}

#[test]
fn bodies_with_a_length_chunks_or_until_close() {
    let (url, server) = serve(|s| {
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nX-A: b\r\n\r\nabcEXTRA");
    });
    let r = get(&url).unwrap();
    assert_eq!(
        (r.status, r.text().as_str(), r.header("X-A")),
        (200, "abc", Some("b"))
    );
    let req = server.join().unwrap();
    assert!(req.starts_with("GET /x HTTP/1.1\r\nHost: 127.0.0.1:"));
    assert!(req.contains("Connection: close\r\n"));

    let r = get(&serve_raw(
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5;x=y\r\nhello\r\n6\r\n world\r\n0\r\nTrailer: t\r\n\r\n",
    ))
    .unwrap();
    assert_eq!(r.body, b"hello world");
    let r = get(&serve_raw(b"HTTP/1.0 500 Oops\r\n\r\nfault")).unwrap();
    assert_eq!((r.status, r.text().as_str()), (500, "fault"));
    let r = get(&serve_raw(b"HTTP/1.1 204 No Content\r\n\r\n")).unwrap();
    assert!(r.is_success() && r.body.is_empty());
}

#[test]
fn a_device_that_sends_odd_headers_is_understood() {
    // Header names in any case, bare line feeds, a header without a colon.
    let r = get(&serve_raw(
        b"HTTP/1.1 200 OK\nCONTENT-LENGTH: 2\nSERVER: x\nnonsense\n\nok",
    ))
    .unwrap();
    assert_eq!(
        (r.body.as_slice(), r.header("server"), r.header("Server")),
        (&b"ok"[..], Some("x"), Some("x"))
    );
}

#[test]
fn the_request_carries_the_headers_and_body_it_was_given() {
    let (url, server) = serve(|s| {
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
    });
    request(
        "POST",
        &url,
        &[("SOAPACTION", "\"a#b\""), ("X-Test", "1")],
        b"{}",
        &Limits::new(T),
    )
    .unwrap();
    let req = server.join().unwrap();
    assert!(req.starts_with("POST /x HTTP/1.1\r\n"));
    assert!(req.contains("SOAPACTION: \"a#b\"\r\n") && req.contains("X-Test: 1\r\n"));
    assert!(req.contains("Content-Length: 2\r\n"));
}

#[test]
fn a_truncated_or_malformed_answer_is_an_error() {
    for raw in [
        &b"garbage\r\n\r\n"[..],
        b"HTTP/2 200 OK\r\n\r\n",
        b"HTTP/1.1 abc OK\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nContent-Length: 50\r\n\r\nshort",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhel",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhelloXX\r\n0\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0\r\nTrailer: unfinished",
        b"",
    ] {
        assert!(
            matches!(read(raw, &Limits::new(T)), Err(HttpError::Protocol(_))),
            "{:?}",
            String::from_utf8_lossy(raw)
        );
    }
}

#[test]
fn hostile_lengths_are_refused_without_allocating_them() {
    let mut limits = Limits::new(T);
    limits.max_body = 1024;
    for raw in [
        &b"HTTP/1.1 200 OK\r\nContent-Length: 999999999\r\n\r\n"[..],
        b"HTTP/1.1 200 OK\r\nContent-Length: 18446744073709551615\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nContent-Length: 99999999999999999999999\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nContent-Length: -5\r\n\r\nabc",
        b"HTTP/1.1 200 OK\r\nContent-Length: +3\r\n\r\nabc",
        b"HTTP/1.1 200 OK\r\nContent-Length: 3 3\r\n\r\nabc",
        b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nContent-Length: 4\r\n\r\nabcd",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nffffffffffffffff\r\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n10000000000000000\r\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n-1\r\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n+5\r\nhello\r\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1\r\na\r\nffffffffffffffff\r\n",
    ] {
        assert!(
            matches!(read(raw, &limits), Err(HttpError::Protocol(_))),
            "{:?}",
            String::from_utf8_lossy(raw)
        );
    }
    // Equal repeated lengths are fine.
    let r = read(
        b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nContent-Length: 3\r\n\r\nabc",
        &limits,
    )
    .unwrap();
    assert_eq!(r.body, b"abc");
}

#[test]
fn many_small_chunks_are_capped_by_the_body_limit() {
    let mut limits = Limits::new(T);
    limits.max_body = 100;
    let mut raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
    for _ in 0..200 {
        raw.extend_from_slice(b"1\r\na\r\n");
    }
    raw.extend_from_slice(b"0\r\n\r\n");
    assert_eq!(
        read(&raw, &limits).unwrap_err(),
        HttpError::Protocol("body too large".into())
    );
    // Right at the limit it passes.
    limits.max_body = 200;
    assert_eq!(read(&raw, &limits).unwrap().body.len(), 200);
}

#[test]
fn a_body_without_a_length_is_capped() {
    let mut limits = Limits::new(T);
    limits.max_body = 10;
    let mut raw = b"HTTP/1.0 200 OK\r\n\r\n".to_vec();
    raw.extend_from_slice(&[b'a'; 11]);
    assert_eq!(
        read(&raw, &limits).unwrap_err(),
        HttpError::Protocol("body too large".into())
    );
}

#[test]
fn header_floods_are_refused() {
    let mut limits = Limits::new(T);
    limits.max_head = 1024;
    // One huge header.
    let mut raw = b"HTTP/1.1 200 OK\r\nX-Big: ".to_vec();
    raw.extend(std::iter::repeat_n(b'a', 2048));
    raw.extend_from_slice(b"\r\n\r\n");
    assert_eq!(
        read(&raw, &limits).unwrap_err(),
        HttpError::Protocol("header too large".into())
    );
    // Many small ones: the budget is for the whole head.
    let mut raw = b"HTTP/1.1 200 OK\r\n".to_vec();
    for i in 0..500 {
        raw.extend_from_slice(format!("X-{i}: v\r\n").as_bytes());
    }
    raw.extend_from_slice(b"\r\n");
    assert_eq!(
        read(&raw, &limits).unwrap_err(),
        HttpError::Protocol("header too large".into())
    );
    // A trailer flood after the last chunk.
    let mut raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n".to_vec();
    for _ in 0..5000 {
        raw.extend_from_slice(b"T: v\r\n");
    }
    assert!(matches!(
        read(&raw, &Limits::new(T)),
        Err(HttpError::Protocol(_))
    ));
}

#[test]
fn a_silent_or_slow_server_ends_at_the_deadline() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = parse_url(&format!(
        "http://127.0.0.1:{}/",
        listener.local_addr().unwrap().port()
    ))
    .unwrap();
    let started = Instant::now();
    assert_eq!(
        request(
            "GET",
            &url,
            &[],
            &[],
            &Limits::new(Duration::from_millis(300))
        )
        .unwrap_err(),
        HttpError::Timeout
    );
    assert!(started.elapsed() < Duration::from_secs(3));
    drop(listener);
    assert!(matches!(get(&url), Err(HttpError::Io(_))));

    // A body that drips one byte at a time never gets past the deadline of the whole exchange.
    let (url, _server) = serve(|s| {
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\n");
        for _ in 0..1000 {
            if s.write_all(b"a").is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    });
    let started = Instant::now();
    assert_eq!(
        request(
            "GET",
            &url,
            &[],
            &[],
            &Limits::new(Duration::from_millis(400))
        )
        .unwrap_err(),
        HttpError::Timeout
    );
    assert!(started.elapsed() < Duration::from_secs(3));
}

#[test]
fn https_is_not_spoken() {
    let url = parse_url("https://127.0.0.1:9/").unwrap();
    assert!(matches!(get(&url), Err(HttpError::InvalidUrl(_))));
}

fn redirecting(location: &'static str) -> Url {
    serve(move |s| {
        let _ = s.write_all(
            format!("HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\n\r\n")
                .as_bytes(),
        );
    })
    .0
}

#[test]
fn redirects_are_followed_only_when_asked_and_only_on_the_same_host() {
    // Not asked: the redirect is the answer.
    let url = redirecting("http://elsewhere.example/");
    assert_eq!(get(&url).unwrap().status, 302);

    let mut limits = Limits::new(T);
    limits.max_redirects = 2;
    for location in [
        "http://elsewhere.example/",
        "https://127.0.0.1/",
        "//elsewhere.example/x",
        "ftp://127.0.0.1/",
        "http://127.0.0.1:1/",
        "next",
    ] {
        let url = redirecting(location);
        assert!(
            matches!(
                request("GET", &url, &[], &[], &limits),
                Err(HttpError::Protocol(_))
            ),
            "{location}"
        );
    }
    // A redirect to a path of the same server is followed, and a loop ends.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().take(3) {
            let mut s = stream.unwrap();
            let mut buf = [0u8; 1024];
            let n = s.read(&mut buf).unwrap();
            let reply = if buf[..n].starts_with(b"GET /final ") {
                "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok"
            } else {
                "HTTP/1.1 301 Moved\r\nLocation: /final\r\nContent-Length: 0\r\n\r\n"
            };
            let _ = s.write_all(reply.as_bytes());
        }
    });
    let url = parse_url(&format!("http://127.0.0.1:{port}/start")).unwrap();
    assert_eq!(request("GET", &url, &[], &[], &limits).unwrap().body, b"ok");

    let (url, _s) = serve(|s| {
        let _ = s.write_all(b"HTTP/1.1 302 Found\r\nContent-Length: 0\r\n\r\n");
    });
    assert!(matches!(
        request("GET", &url, &[], &[], &limits),
        Err(HttpError::Protocol(_))
    ));
}

#[test]
fn a_lenient_caller_puts_up_with_a_sloppy_device() {
    let mut limits = Limits::new(T);
    limits.lenient = true;
    // Shorter than announced: what came is the body.
    let r = read(
        b"HTTP/1.1 200 OK\r\nContent-Length: 50\r\n\r\nshort",
        &limits,
    )
    .unwrap();
    assert_eq!(r.body, b"short");
    // Not a number: until the connection closes.
    let r = read(
        b"HTTP/1.1 200 OK\r\nContent-Length: abc\r\n\r\nrest",
        &limits,
    )
    .unwrap();
    assert_eq!(r.body, b"rest");
    // The limits still hold.
    limits.max_body = 3;
    assert!(
        read(
            b"HTTP/1.1 200 OK\r\nContent-Length: 50\r\n\r\nshort",
            &limits
        )
        .is_err()
    );
    assert!(
        read(
            b"HTTP/1.1 200 OK\r\nContent-Length: x\r\n\r\nlonger",
            &limits
        )
        .is_err()
    );
    // A truncated chunked body is still an error.
    limits.max_body = 100;
    assert!(
        read(
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhel",
            &limits
        )
        .is_err()
    );
}

#[test]
fn folded_header_lines_are_joined() {
    let r = read(
        b"HTTP/1.1 200 OK\r\nX-Long: one\r\n two\r\n\tthree\r\nContent-Length: 0\r\n\r\n",
        &Limits::new(T),
    )
    .unwrap();
    assert_eq!(r.header("x-long"), Some("one two three"));
    // A fold with nothing before it is dropped.
    let r = read(
        b"HTTP/1.1 200 OK\r\n stray\r\nContent-Length: 0\r\n\r\n",
        &Limits::new(T),
    )
    .unwrap();
    assert!(r.headers.iter().all(|(k, _)| k != "stray"));
}

#[test]
fn line_breaks_in_the_request_are_refused() {
    let url = parse_url("http://127.0.0.1:9/x").unwrap();
    let limits = Limits::new(T);
    for headers in [
        &[("X-A", "a\r\nX-B: b")][..],
        &[("X-A", "a\nb")],
        &[("X-A", "a\0")],
        &[("X-A\r\nX-B", "b")],
        &[("X A", "b")],
        &[("", "b")],
    ] {
        assert!(
            matches!(
                request("GET", &url, headers, &[], &limits),
                Err(HttpError::Protocol(_))
            ),
            "{headers:?}"
        );
    }
    assert!(matches!(
        request("GET\r\nX: y", &url, &[], &[], &limits),
        Err(HttpError::Protocol(_))
    ));
    // A target built by hand, not by `parse_url`.
    for path in ["/a\r\nHost: evil", "/a b", "a", "/\0"] {
        let bad = Url {
            path: path.into(),
            ..url.clone()
        };
        assert!(
            matches!(
                request("GET", &bad, &[], &[], &limits),
                Err(HttpError::InvalidUrl(_))
            ),
            "{path:?}"
        );
    }
}
