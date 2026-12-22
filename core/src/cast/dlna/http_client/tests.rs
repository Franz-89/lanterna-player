use super::*;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::Instant;

#[test]
fn urls_of_a_device() {
    let u = parse_url("http://192.168.1.5:1819/a/b?x=1").unwrap();
    assert_eq!(
        (u.host.as_str(), u.port, u.path.as_str()),
        ("192.168.1.5", 1819, "/a/b?x=1")
    );
    assert!(parse_url("https://host/").is_err());
    assert!(parse_url("http://user@host/").is_err());
    assert!(parse_url("http://h:0/").is_err());
    assert!(parse_url("http://:80/").is_err());
    assert!(parse_url("http://h:port/").is_err());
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

#[test]
fn a_sloppy_device_is_put_up_with_but_garbage_is_a_parse_error() {
    let t = Duration::from_secs(5);
    let r = get(
        &serve_once(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nabc".to_vec()),
        t,
    )
    .unwrap();
    assert_eq!(r.text(), "abc");
    let r = get(
        &serve_once(b"HTTP/1.1 200 OK\r\nContent-Length: ?\r\n\r\nabc".to_vec()),
        t,
    )
    .unwrap();
    assert_eq!(r.text(), "abc");
    assert!(matches!(
        get(&serve_once(b"garbage\r\n\r\n".to_vec()), t),
        Err(DlnaError::Parse(_))
    ));
}
