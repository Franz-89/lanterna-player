use super::*;
use std::net::TcpListener;

#[test]
fn urls() {
    let u = parse_url("http://192.168.1.5:1819/a/b?x=1").unwrap();
    assert_eq!(
        (u.host.as_str(), u.port, u.path.as_str()),
        ("192.168.1.5", 1819, "/a/b?x=1")
    );
    assert_eq!(parse_url("http://host").unwrap().path, "/");
    assert_eq!(parse_url("HTTP://host:80?q").unwrap().path, "/?q");
    let v6 = parse_url("http://[fe80::1]:8080/x").unwrap();
    assert_eq!((v6.host.as_str(), v6.port), ("fe80::1", 8080));
    assert_eq!(v6.host_header(), "[fe80::1]:8080");
    assert!(parse_url("https://host/").is_err());
    assert!(parse_url("http://:80/").is_err());
    assert!(parse_url("http://h:port/").is_err());
}

#[test]
fn chunked_decoding() {
    assert_eq!(
        decode_chunked(b"5\r\nhello\r\n6;ext=1\r\n world\r\n0\r\n\r\n").unwrap(),
        b"hello world"
    );
    assert!(decode_chunked(b"5\r\nhel").is_none());
    assert!(decode_chunked(b"5\r\nhello\r\n").is_none());
    assert!(decode_chunked(b"zz\r\n").is_none());
}

fn serve_once(reply: Vec<u8>) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let mut b = [0u8; 4096];
        let _ = s.read(&mut b);
        s.write_all(&reply).unwrap();
    });
    format!("http://127.0.0.1:{port}/x")
}

#[test]
fn content_length_chunked_and_eof_bodies() {
    let t = Duration::from_secs(5);
    let r = get(
        &serve_once(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nX-A: b\r\n\r\nabcEXTRA".to_vec()),
        t,
    )
    .unwrap();
    assert_eq!(
        (r.status, r.text().as_str(), r.header("x-a")),
        (200, "abc", Some("b"))
    );
    let r = get(
        &serve_once(
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nhi\r\n0\r\n\r\n".to_vec(),
        ),
        t,
    )
    .unwrap();
    assert_eq!(r.text(), "hi");
    let r = get(&serve_once(b"HTTP/1.0 500 Oops\r\n\r\nfault".to_vec()), t).unwrap();
    assert_eq!((r.status, r.text().as_str()), (500, "fault"));
}

#[test]
fn read_timeout_and_refused() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/", l.local_addr().unwrap().port());
    let t0 = Instant::now();
    assert_eq!(
        get(&url, Duration::from_millis(300)).unwrap_err(),
        DlnaError::Timeout
    );
    assert!(t0.elapsed() < Duration::from_secs(3));
    drop(l);
    assert!(matches!(
        get(&url, Duration::from_secs(2)),
        Err(DlnaError::Io(_)) | Err(DlnaError::Timeout)
    ));
}
