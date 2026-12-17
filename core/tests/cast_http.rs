//! Integration tests of the cast HTTP server over real sockets on 127.0.0.1.

use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lanterna_core::{CastServer, LiveSource, ServerConfig, SidecarSub};

const LO: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

fn server_with(allowed: Vec<IpAddr>) -> CastServer {
    CastServer::start(ServerConfig { bind_ip: LO, allowed_peers: allowed }).unwrap()
}

fn server() -> CastServer {
    server_with(vec![LO])
}

struct Resp {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Resp {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

fn host_port(url: &str) -> (String, String) {
    let rest = url.strip_prefix("http://").unwrap();
    let (hp, path) = rest.split_once('/').unwrap();
    (hp.to_string(), format!("/{path}"))
}

fn request(url: &str, method: &str, range: Option<&str>) -> Resp {
    let (hp, path) = host_port(url);
    let mut s = TcpStream::connect(&hp).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {hp}\r\nConnection: close\r\n");
    if let Some(r) = range {
        req.push_str(&format!("Range: {r}\r\n"));
    }
    req.push_str("\r\n");
    s.write_all(req.as_bytes()).unwrap();
    let mut raw = Vec::new();
    let _ = s.read_to_end(&mut raw);
    parse(&raw)
}

fn parse(raw: &[u8]) -> Resp {
    let pos = raw.windows(4).position(|w| w == b"\r\n\r\n").expect("no head");
    let head = String::from_utf8_lossy(&raw[..pos]).to_string();
    let mut lines = head.split("\r\n");
    let status = lines.next().unwrap().split(' ').nth(1).unwrap().parse().unwrap();
    let headers = lines.filter_map(|l| l.split_once(": ")).map(|(k, v)| (k.to_string(), v.to_string())).collect();
    Resp { status, headers, body: raw[pos + 4..].to_vec() }
}

fn get(url: &str, range: Option<&str>) -> Resp {
    request(url, "GET", range)
}

fn temp_file(len: usize) -> (tempfile::TempDir, std::path::PathBuf, Vec<u8>) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("clip.MKV");
    let data: Vec<u8> = (0..len).map(|i| (i % 253) as u8).collect();
    std::fs::write(&path, &data).unwrap();
    (dir, path, data)
}

#[test]
fn file_get_head_and_ranges() {
    let (_d, path, data) = temp_file(600_000);
    let srv = server();
    let url = srv.set_file(&path, "video/x-matroska", None);
    assert!(url.ends_with(".mkv"), "{url}");

    let r = get(&url, None);
    assert_eq!(r.status, 200);
    assert_eq!(r.body, data);
    assert_eq!(r.header("Accept-Ranges"), Some("bytes"));
    assert_eq!(r.header("Content-Type"), Some("video/x-matroska"));
    assert_eq!(r.header("transferMode.dlna.org"), Some("Streaming"));
    assert_eq!(
        r.header("contentFeatures.dlna.org"),
        Some("DLNA.ORG_OP=01;DLNA.ORG_CI=0;DLNA.ORG_FLAGS=01700000000000000000000000000000")
    );
    assert!(r.header("CaptionInfo.sec").is_none());

    let h = request(&url, "HEAD", None);
    assert_eq!(h.status, 200);
    assert_eq!(h.header("Content-Length"), Some("600000"));
    assert!(h.body.is_empty());

    let r = get(&url, Some("bytes=1000-"));
    assert_eq!(r.status, 206);
    assert_eq!(r.header("Content-Range"), Some("bytes 1000-599999/600000"));
    assert_eq!(r.body, data[1000..]);

    let r = get(&url, Some("bytes=10-19"));
    assert_eq!(r.status, 206);
    assert_eq!(r.header("Content-Length"), Some("10"));
    assert_eq!(r.body, data[10..20]);

    let r = get(&url, Some("bytes=-500"));
    assert_eq!(r.status, 206);
    assert_eq!(r.body, data[599_500..]);

    let r = get(&url, Some("bytes=600000-"));
    assert_eq!(r.status, 416);
    assert_eq!(r.header("Content-Range"), Some("bytes */600000"));

    // Invalid range: ignored, whole file.
    assert_eq!(get(&url, Some("bytes=9-5")).status, 200);
    // Other methods.
    assert_eq!(request(&url, "POST", None).status, 405);
}

#[test]
fn wrong_token_and_unknown_paths_are_404() {
    let (_d, path, _) = temp_file(10);
    let srv = server();
    let url = srv.set_file(&path, "video/mp4", None);
    let (hp, p) = host_port(&url);
    let bad = format!("http://{hp}{}", p.replacen(&p[1..33], &"0".repeat(32), 1));
    assert_eq!(get(&bad, None).status, 404);
    assert_eq!(get(&format!("http://{hp}/"), None).status, 404);
    assert_eq!(get(&url.replace("/media/", "/other/"), None).status, 404);
}

#[test]
fn peer_not_allowed_gets_403() {
    let (_d, path, _) = temp_file(10);
    let srv = server_with(vec![IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1))]);
    let url = srv.set_file(&path, "video/mp4", None);
    assert_eq!(get(&url, None).status, 403);
}

#[test]
fn sidecar_subtitle_and_cover() {
    let (_d, path, _) = temp_file(10);
    let srv = server();
    let url = srv.set_file(&path, "video/mp4", Some(SidecarSub { srt: b"1\n00:00:01,000 --> 00:00:02,000\nhi\n".to_vec() }));
    let sub_url = srv.subtitle_url().unwrap();
    assert!(sub_url.ends_with(".srt"));
    let r = get(&url, None);
    assert_eq!(r.header("CaptionInfo.sec"), Some(sub_url.as_str()));
    let s = get(&sub_url, None);
    assert_eq!(s.status, 200);
    assert_eq!(s.header("Content-Type"), Some("text/srt;charset=utf-8"));
    assert!(s.body.starts_with(b"1\n00:00:01"));

    let cover = srv.set_cover(vec![1, 2, 3], "image/png");
    assert!(cover.ends_with(".png"));
    assert_eq!(get(&cover, None).body, vec![1, 2, 3]);
}

#[test]
fn replace_and_clear_give_404() {
    let (_d, path, _) = temp_file(10);
    let srv = server();
    let first = srv.set_file(&path, "video/mp4", None);
    let second = srv.set_file(&path, "video/mp4", None);
    assert_ne!(first, second);
    assert_eq!(get(&first, None).status, 404);
    assert_eq!(get(&second, None).status, 200);
    srv.clear();
    assert_eq!(get(&second, None).status, 404);
}

// ---- live ----------------------------------------------------------------------------------

struct Fake {
    starts: Arc<Mutex<Vec<f64>>>,
    dropped: Arc<AtomicBool>,
    produce: u64,
}

struct FakeReader {
    left: u64,
    pos: u64,
    dropped: Arc<AtomicBool>,
}

impl Read for FakeReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = (buf.len() as u64).min(self.left) as usize;
        for b in &mut buf[..n] {
            *b = (self.pos % 251) as u8;
            self.pos += 1;
        }
        self.left -= n as u64;
        Ok(n)
    }
}

impl Drop for FakeReader {
    fn drop(&mut self) {
        self.dropped.store(true, Ordering::SeqCst);
    }
}

impl LiveSource for Fake {
    fn open(&self, start: f64) -> io::Result<Box<dyn Read + Send>> {
        self.starts.lock().unwrap().push(start);
        Ok(Box::new(FakeReader { left: self.produce, pos: 0, dropped: self.dropped.clone() }))
    }
}

type FakeParts = (Box<dyn LiveSource>, Arc<Mutex<Vec<f64>>>, Arc<AtomicBool>);

fn fake(produce: u64) -> FakeParts {
    let starts = Arc::new(Mutex::new(Vec::new()));
    let dropped = Arc::new(AtomicBool::new(false));
    (Box::new(Fake { starts: starts.clone(), dropped: dropped.clone(), produce }), starts, dropped)
}

fn expected(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i % 251) as u8).collect()
}

#[test]
fn live_full_range_hint_and_cap() {
    let srv = server();
    let (src, starts, _) = fake(5000);
    let sub = SidecarSub { srt: b"x".to_vec() };
    let url = srv.set_live(src, "video/mpeg", 1000, 100.0, Some(sub));
    assert!(url.ends_with(".ts"));

    // Full GET: Content-Length capping (the source would give 5000 bytes).
    let r = get(&url, None);
    assert_eq!(r.status, 200);
    assert_eq!(r.header("Content-Length"), Some("1000"));
    assert_eq!(r.body, expected(1000));
    assert_eq!(r.header("Accept-Ranges"), Some("bytes"));
    assert!(r.header("contentFeatures.dlna.org").unwrap().starts_with("DLNA.ORG_PN=MPEG_TS_HD_NA;"));
    assert_eq!(r.header("CaptionInfo.sec"), srv.subtitle_url().as_deref());
    assert_eq!(starts.lock().unwrap().as_slice(), &[0.0]);

    // Range maps to time.
    let r = get(&url, Some("bytes=500-"));
    assert_eq!(r.status, 206);
    assert_eq!(r.header("Content-Range"), Some("bytes 500-999/1000"));
    assert_eq!(r.header("Content-Length"), Some("500"));
    assert_eq!(r.body, expected(500));
    assert_eq!(starts.lock().unwrap().last(), Some(&50.0));

    // A fresh hint wins, and is consumed.
    srv.seek_hint(12.5);
    get(&url, Some("bytes=500-"));
    assert_eq!(starts.lock().unwrap().last(), Some(&12.5));
    get(&url, Some("bytes=500-"));
    assert_eq!(starts.lock().unwrap().last(), Some(&50.0));

    assert_eq!(get(&url, Some("bytes=1000-")).status, 416);
}

#[test]
fn live_short_source_just_closes() {
    let srv = server();
    let (src, _, _) = fake(100);
    let url = srv.set_live(src, "video/mpeg", 1000, 10.0, None);
    let r = get(&url, None);
    assert_eq!(r.header("Content-Length"), Some("1000"));
    assert_eq!(r.body.len(), 100);
}

#[test]
fn live_tail_probe_does_not_open_source() {
    let srv = server();
    let (src, starts, _) = fake(5000);
    let url = srv.set_live(src, "video/mpeg", 1_000_000, 100.0, None);
    let r = get(&url, Some("bytes=995000-"));
    assert_eq!(r.status, 206);
    assert_eq!(r.header("Content-Length"), Some("5000"));
    assert_eq!(r.header("Content-Range"), Some("bytes 995000-999999/1000000"));
    assert!(r.body.is_empty());
    assert!(starts.lock().unwrap().is_empty());
}

#[test]
fn live_client_disconnect_drops_reader() {
    let srv = server();
    let (src, _, dropped) = fake(u64::MAX / 2);
    let url = srv.set_live(src, "video/mpeg", 1 << 40, 1000.0, None);
    let (hp, path) = host_port(&url);
    let mut s = TcpStream::connect(&hp).unwrap();
    s.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes()).unwrap();
    let mut buf = [0u8; 4096];
    s.read_exact(&mut buf).unwrap();
    drop(s);
    let t = Instant::now();
    while !dropped.load(Ordering::SeqCst) && t.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(dropped.load(Ordering::SeqCst), "reader was not dropped");
}

#[test]
fn replace_closes_running_stream() {
    let srv = server();
    let (src, _, dropped) = fake(u64::MAX / 2);
    let url = srv.set_live(src, "video/mpeg", 1 << 40, 1000.0, None);
    let (hp, path) = host_port(&url);
    let mut s = TcpStream::connect(&hp).unwrap();
    s.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes()).unwrap();
    let mut buf = [0u8; 4096];
    s.read_exact(&mut buf).unwrap();
    srv.clear();
    let t = Instant::now();
    while !dropped.load(Ordering::SeqCst) && t.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(dropped.load(Ordering::SeqCst));
}

#[test]
fn ninth_connection_gets_503() {
    let (_d, path, _) = temp_file(10);
    let srv = server();
    let url = srv.set_file(&path, "video/mp4", None);
    let (hp, _) = host_port(&url);
    let idle: Vec<TcpStream> = (0..8).map(|_| TcpStream::connect(&hp).unwrap()).collect();
    std::thread::sleep(Duration::from_millis(400));
    let mut s = TcpStream::connect(&hp).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut raw = Vec::new();
    let _ = s.read_to_end(&mut raw);
    assert_eq!(parse(&raw).status, 503);
    drop(idle);
}

#[test]
fn stop_returns_promptly_with_open_connections() {
    let (_d, path, _) = temp_file(10);
    let srv = server();
    let url = srv.set_file(&path, "video/mp4", None);
    let (hp, _) = host_port(&url);
    let _idle = TcpStream::connect(&hp).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    let t = Instant::now();
    srv.stop();
    assert!(t.elapsed() < Duration::from_secs(2), "stop took {:?}", t.elapsed());
    assert!(TcpStream::connect_timeout(&hp.parse().unwrap(), Duration::from_millis(500)).is_err());
}

#[test]
fn requests_served_counts_allowed_peers_only() {
    let s = server();
    assert_eq!(s.requests_served(), 0);
    let url = s.set_cover(b"x".to_vec(), "image/jpeg");
    assert_eq!(request(&url, "GET", None).status, 200);
    let end = Instant::now() + Duration::from_secs(2);
    while s.requests_served() < 1 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(s.requests_served(), 1);
    assert_eq!(request(&url, "HEAD", None).status, 200);
    let end = Instant::now() + Duration::from_secs(2);
    while s.requests_served() < 2 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(s.requests_served(), 2);
    // A peer that is not allowed gets 403 and is not counted.
    let other = server_with(vec![IpAddr::V4(Ipv4Addr::new(10, 9, 8, 7))]);
    let url = other.set_cover(b"x".to_vec(), "image/jpeg");
    assert_eq!(request(&url, "GET", None).status, 403);
    assert_eq!(other.requests_served(), 0);
}
