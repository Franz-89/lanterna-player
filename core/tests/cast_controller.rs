//! Integration tests of the cast controller (Direct mode) against the fake renderer of `common`
//! and the real casting server, over sockets on 127.0.0.1.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use lanterna_core::cast::dlna::{CommandKind, DlnaError, TransportState};
use lanterna_core::cast::{
    AudioCodec, AudioStream, CastController, CastError, CastListener, CastMedia, CastMode,
    CastPrefs, CastSource, Container, ControllerConfig, EncoderCaps, FfmpegObserver, Hdr,
    HwSupport, SubAction, SubCodec, SubtitleStream, VideoCodec, VideoStream,
};

mod common;
use common::http::host_port;
use common::paths::{repo_root, sample};
use common::poll::poll_until;
use common::*;

const SINK: &str = "http-get:*:video/mp4:*,http-get:*:audio/mp4:*,http-get:*:audio/mpeg:*,http-get:*:video/x-matroska:*";

/// Returns early from a test when a sample or ffmpeg is missing, as the other test files do: machines
/// that have not run `tools/make-samples.sh` (the Linux CI) still run every other test.
macro_rules! require_samples {
    ($($name:expr),+) => {
        for name in [$($name),+] {
            if !sample(name, false).is_file() || !ffmpeg().is_file() {
                eprintln!("SKIPPED: {} or {} is missing", sample(name, false).display(), ffmpeg().display());
                return;
            }
        }
    };
}

/// The `ffmpeg` of the tests: the one `LANTERNA_FFMPEG` names, the one the Windows build ships in
/// `vendor/libmpv`, else the first `ffmpeg` on `PATH` (Homebrew on a Mac). A path that does not exist when
/// there is none, so the tests that need it skip themselves.
fn ffmpeg() -> PathBuf {
    if let Some(path) = std::env::var_os("LANTERNA_FFMPEG")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
    {
        return path;
    }
    let vendored = repo_root().join("vendor").join("libmpv").join("ffmpeg.exe");
    if vendored.is_file() {
        return vendored;
    }
    let name = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|paths| std::env::split_paths(&paths).collect::<Vec<_>>())
        .map(|dir| dir.join(name))
        .find(|p| p.is_file())
        .unwrap_or(vendored)
}

#[derive(Debug, Clone, PartialEq)]
enum Ev {
    State(TransportState),
    Position(Option<f64>),
    Loaded,
    Error(CommandKind),
    SubUnavailable(String),
    NoConnection,
}

#[derive(Default)]
struct Rec(EventLog<Ev>);

impl Rec {
    fn events(&self) -> Vec<Ev> {
        self.0.snapshot()
    }
    fn has(&self, f: impl Fn(&Ev) -> bool) -> bool {
        self.events().iter().any(f)
    }
    fn wait(&self, what: &str, f: impl Fn(&Ev) -> bool) {
        if poll_until(Duration::from_secs(8), Duration::from_millis(10), || {
            self.has(&f)
        }) {
            return;
        }
        panic!("timeout waiting for {what}; events: {:?}", self.events());
    }
}

impl CastListener for Rec {
    fn state(&self, s: TransportState) {
        self.0.push(Ev::State(s));
    }
    fn position(&self, t: Option<f64>, _d: Option<f64>) {
        self.0.push(Ev::Position(t));
    }
    fn loaded(&self) {
        self.0.push(Ev::Loaded);
    }
    fn error(&self, k: CommandKind, _e: DlnaError) {
        self.0.push(Ev::Error(k));
    }
    fn subtitle_unavailable(&self, reason: String) {
        self.0.push(Ev::SubUnavailable(reason));
    }
    fn no_connection(&self) {
        self.0.push(Ev::NoConnection);
    }
}

fn setup(connect_timeout_ms: u64, ffmpeg_path: PathBuf) -> (Fake, CastController, Arc<Rec>) {
    let fake = Fake::start_with_sink(SINK);
    let rec = Arc::new(Rec::default());
    let mut cfg = ControllerConfig::new(ffmpeg_path);
    cfg.connect_timeout = Duration::from_millis(connect_timeout_ms);
    let c = CastController::connect(renderer(&fake), cfg, rec.clone()).expect("connect");
    (fake, c, rec)
}

fn h264(width: u32, height: u32) -> VideoStream {
    VideoStream {
        ff_index: Some(0),
        codec: VideoCodec::H264,
        profile: None,
        bit_depth: 8,
        width,
        height,
        fps: Some(30.0),
        hdr: Hdr::Sdr,
    }
}

fn aac(id: i64, ff_index: i64, default: bool) -> AudioStream {
    AudioStream {
        id,
        ff_index: Some(ff_index),
        codec: AudioCodec::Aac,
        channels: 2,
        default,
    }
}

fn mp4_media() -> CastMedia {
    CastMedia {
        container: Container::Mp4,
        duration: Some(30.0),
        video: Some(h264(1920, 1080)),
        audio: vec![aac(1, 1, true)],
        subtitles: Vec::new(),
    }
}

fn source(path: &Path, start_at: f64) -> CastSource {
    CastSource {
        path: path.to_path_buf(),
        title: "Test Film".into(),
        cover: None,
        start_at,
    }
}

fn wait_actions(fake: &Fake, what: &str, f: impl Fn(&[String]) -> bool) {
    if poll_until(Duration::from_secs(8), Duration::from_millis(10), || {
        f(&fake.actions())
    }) {
        return;
    }
    panic!("timeout waiting for {what}; actions: {:?}", fake.actions());
}

/// Connects to `url` and sends a `GET` (with the optional `Range`) that asks the server to close afterwards.
fn send_get(url: &str, range: Option<&str>) -> TcpStream {
    let (host, path) = host_port(url);
    let mut s = TcpStream::connect(&host).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let mut req = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n");
    if let Some(r) = range {
        req.push_str(&format!("Range: {r}\r\n"));
    }
    s.write_all(format!("{req}\r\n").as_bytes()).unwrap();
    s
}

/// GETs `url`; returns the status and the body.
fn get(url: &str, range: Option<&str>) -> (u16, Vec<u8>) {
    let mut s = send_get(url, range);
    let mut raw = Vec::new();
    let _ = s.read_to_end(&mut raw);
    let pos = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("no head");
    let status = String::from_utf8_lossy(&raw[..pos])
        .split(' ')
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    (status, raw[pos + 4..].to_vec())
}

/// The first URL in `body` that contains `marker` (the SOAP body is XML, but these URLs have no `&`).
fn url_with(body: &str, marker: &str) -> Option<String> {
    let at = body.find(marker)?;
    let start = body[..at].rfind("http://")?;
    let end = body[at..]
        .find(['<', '"', ' ', '&'])
        .map_or(body.len(), |e| at + e);
    Some(body[start..end].to_string())
}

fn set_uri_body(fake: &Fake) -> String {
    fake.body_of("SetAVTransportURI")
        .pop()
        .expect("SetAVTransportURI was sent")
}

#[test]
fn phone_remote_and_tv_share_a_port_and_release_it_independently() {
    use lanterna_core::cast::http::LanHttp;
    use lanterna_core::cast::http::remote::{RemoteControl, RemoteNetwork, RemotePage};
    use std::net::Ipv4Addr;

    let lan = Arc::new(LanHttp::default());
    let start_remote = || {
        RemoteControl::start(
            Arc::clone(&lan),
            RemoteNetwork::new(Ipv4Addr::LOCALHOST, 8).unwrap(),
            RemotePage {
                language: "en".into(),
                strings: serde_json::Value::Null,
                theme: String::new(),
            },
            || {},
        )
        .unwrap()
    };
    let remote = start_remote();
    let old_address = remote.address();
    let (address, _) = host_port(&old_address);
    let fake = Fake::start_with_sink(SINK);
    let controller = CastController::connect_on(
        renderer(&fake),
        ControllerConfig::new(PathBuf::new()),
        Arc::new(Rec::default()),
        Some(&lan),
    )
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("example.mp4");
    std::fs::write(&file, b"example video").unwrap();
    controller
        .cast(&mp4_media(), source(&file, 0.0), &CastPrefs::default())
        .unwrap();
    assert!(poll_until(
        Duration::from_secs(3),
        Duration::from_millis(10),
        || { !fake.body_of("SetAVTransportURI").is_empty() }
    ));
    let media = url_with(&set_uri_body(&fake), "/media/").unwrap();
    assert_eq!(host_port(&media).0, address);
    assert_eq!(get(&old_address, None).0, 200);
    drop(remote);
    assert_eq!(get(&old_address, None).0, 404);
    assert_eq!(get(&media, None), (200, b"example video".to_vec()));

    let remote = start_remote();
    assert_eq!(host_port(&remote.address()).0, address);
    assert_eq!(get(&old_address, None).0, 404);
    controller.disconnect();
    assert_eq!(get(&media, None).0, 404);
    assert_eq!(get(&remote.address(), None).0, 200);
    drop(remote);
    assert!(TcpStream::connect(&address).is_err());
}

#[test]
fn a_new_cast_waits_for_the_old_one_to_finish_stopping_its_tv() {
    use lanterna_core::cast::http::LanHttp;

    let lan = Arc::new(LanHttp::default());
    let connect = |fake: &Fake| {
        CastController::connect_on(
            renderer(fake),
            ControllerConfig::new(PathBuf::new()),
            Arc::new(Rec::default()),
            Some(&lan),
        )
    };
    let fake = Fake::start_with_sink(SINK);
    let first = Arc::new(connect(&fake).unwrap());
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("example.mp4");
    std::fs::write(&file, b"example video").unwrap();
    first
        .cast(&mp4_media(), source(&file, 0.0), &CastPrefs::default())
        .unwrap();
    assert!(poll_until(
        Duration::from_secs(3),
        Duration::from_millis(10),
        || { !fake.body_of("SetAVTransportURI").is_empty() }
    ));
    // The TV is slow to answer the stop: the lease is held until it has.
    fake.state.lock().unwrap().stop_delay = Duration::from_millis(1500);
    let stopping = {
        let first = Arc::clone(&first);
        thread::spawn(move || first.disconnect())
    };
    thread::sleep(Duration::from_millis(300));
    // "Stop casting" and an immediate choice of a TV must not fail with "already has a TV".
    let other = Fake::start_with_sink(SINK);
    let second = connect(&other).expect("the second cast waits for the first one's listener");
    // The first stop reached its TV before the lease went.
    assert!(
        fake.state
            .lock()
            .unwrap()
            .log
            .iter()
            .filter(|(a, _)| a == "Stop")
            .count()
            >= 2
    );
    stopping.join().unwrap();
    second.disconnect();
}

#[test]
fn direct_cast_sends_stop_set_uri_play_and_the_tv_can_download_the_file() {
    require_samples!("h264-1080p.mp4");
    let (fake, c, rec) = setup(5000, ffmpeg());
    let file = sample("h264-1080p.mp4", false);
    let plan = c
        .cast(&mp4_media(), source(&file, 0.0), &CastPrefs::default())
        .unwrap();
    assert_eq!(plan.mode, CastMode::Direct);
    assert_eq!(plan.subtitles, SubAction::None);

    wait_actions(&fake, "stop, set uri, play", |a| {
        let i = |n: &str| a.iter().position(|x| x == n);
        matches!((i("Stop"), i("SetAVTransportURI"), i("Play")), (Some(s), Some(u), Some(p)) if s < u && u < p)
    });
    rec.wait("loaded", |e| *e == Ev::Loaded);
    let body = set_uri_body(&fake);
    let url = url_with(&body, "/media/").expect("media URL in the request");
    assert!(
        body.contains("&lt;dc:title&gt;Test Film&lt;/dc:title&gt;"),
        "{body}"
    );
    assert!(
        body.contains("object.item.videoItem")
            && body.contains("video/mp4")
            && body.contains(&format!(
                "size=&quot;{}&quot;",
                std::fs::metadata(&file).unwrap().len()
            )),
        "{body}"
    );
    assert!(body.contains("duration=&quot;0:00:30.000&quot;"), "{body}");
    assert!(!body.contains("CaptionInfo"), "no subtitle chosen");
    // The "TV" downloads the file from the server.
    let (status, bytes) = get(&url, None);
    assert_eq!(status, 200);
    assert_eq!(bytes, std::fs::read(&file).unwrap());
    let (status, bytes) = get(&url, Some("bytes=100-199"));
    assert_eq!((status, bytes.len()), (206, 100));
    assert!(!rec.has(|e| *e == Ev::NoConnection));
}

#[test]
fn start_position_seeks_after_loading() {
    require_samples!("h264-1080p.mp4");
    let (fake, c, _rec) = setup(5000, ffmpeg());
    c.cast(
        &mp4_media(),
        source(&sample("h264-1080p.mp4", false), 12.0),
        &CastPrefs::default(),
    )
    .unwrap();
    wait_actions(&fake, "seek", |a| a.iter().any(|x| x == "Seek"));
    assert!(fake.body_of("Seek").pop().unwrap().contains("0:00:12"));
}

#[test]
fn external_srt_is_converted_to_utf8_served_and_listed_in_the_didl() {
    let dir = tempfile::tempdir().unwrap();
    let media_file = dir.path().join("film.mp4");
    std::fs::write(&media_file, vec![0u8; 4096]).unwrap();
    let srt = dir.path().join("film.srt");
    // Latin-1 "perche" with accent: not valid UTF-8.
    std::fs::write(
        &srt,
        b"1\r\n00:00:01,000 --> 00:00:02,000\r\nperch\xE9 no\r\n",
    )
    .unwrap();
    let mut media = mp4_media();
    media.subtitles = vec![SubtitleStream {
        id: 1,
        ff_index: None,
        codec: SubCodec::Srt,
        external: true,
        external_path: Some(srt),
        default: false,
    }];

    let (fake, c, rec) = setup(5000, ffmpeg());
    let prefs = CastPrefs {
        sub_track: Some(1),
        ..Default::default()
    };
    let plan = c.cast(&media, source(&media_file, 0.0), &prefs).unwrap();
    assert_eq!(plan.mode, CastMode::Direct);
    assert_eq!(
        plan.subtitles,
        SubAction::Sidecar {
            track_id: 1,
            convert_to_srt: false
        }
    );
    wait_actions(&fake, "set uri", |a| {
        a.iter().any(|x| x == "SetAVTransportURI")
    });
    let body = set_uri_body(&fake);
    let sub_url = url_with(&body, "/sub/").expect("subtitle URL in the DIDL");
    assert!(body.contains("CaptionInfoEx"), "{body}");
    let (status, bytes) = get(&sub_url, None);
    assert_eq!(status, 200);
    assert_eq!(
        bytes,
        "1\r\n00:00:01,000 --> 00:00:02,000\r\nperch\u{e9} no\r\n".as_bytes()
    );
    assert!(!rec.has(|e| matches!(e, Ev::SubUnavailable(_))));
}

fn mkv_media() -> CastMedia {
    CastMedia {
        container: Container::Matroska,
        duration: Some(20.0),
        video: Some(h264(1280, 720)),
        audio: vec![aac(1, 1, true), aac(2, 2, true)],
        subtitles: vec![SubtitleStream {
            id: 1,
            ff_index: Some(3),
            codec: SubCodec::Ass,
            external: false,
            external_path: None,
            default: true,
        }],
    }
}

#[test]
fn embedded_ass_subtitle_is_extracted_to_srt_with_ffmpeg() {
    require_samples!("multi-audio-subs.mkv");
    if !ffmpeg().is_file() {
        eprintln!("SKIPPED: {} not found", ffmpeg().display());
        return;
    }
    let (fake, c, rec) = setup(5000, ffmpeg());
    let prefs = CastPrefs {
        sub_track: Some(1),
        ..Default::default()
    };
    let plan = c
        .cast(
            &mkv_media(),
            source(&sample("multi-audio-subs.mkv", false), 0.0),
            &prefs,
        )
        .unwrap();
    assert_eq!(plan.mode, CastMode::Direct);
    assert_eq!(
        plan.subtitles,
        SubAction::Sidecar {
            track_id: 1,
            convert_to_srt: true
        }
    );
    wait_actions(&fake, "set uri", |a| {
        a.iter().any(|x| x == "SetAVTransportURI")
    });
    let body = set_uri_body(&fake);
    assert!(body.contains("video/x-matroska"), "{body}");
    let (status, bytes) = get(&url_with(&body, "/sub/").expect("subtitle URL"), None);
    let text = String::from_utf8(bytes).unwrap();
    assert_eq!(status, 200);
    assert!(
        text.contains("-->") && text.contains("sottotitolo di prova"),
        "{text}"
    );
    assert!(!rec.has(|e| matches!(e, Ev::SubUnavailable(_))));
}

#[test]
fn failing_subtitle_extraction_casts_without_subtitles_and_reports_it() {
    require_samples!("multi-audio-subs.mkv");
    let (fake, c, rec) = setup(5000, PathBuf::from("Z:/no/such/ffmpeg.exe"));
    let prefs = CastPrefs {
        sub_track: Some(1),
        ..Default::default()
    };
    c.cast(
        &mkv_media(),
        source(&sample("multi-audio-subs.mkv", false), 0.0),
        &prefs,
    )
    .expect("cast() itself succeeds");
    rec.wait("subtitle_unavailable", |e| {
        matches!(e, Ev::SubUnavailable(_))
    });
    wait_actions(&fake, "play", |a| a.iter().any(|x| x == "Play"));
    assert!(!set_uri_body(&fake).contains("CaptionInfo"));
}

#[test]
fn watchdog_fires_when_the_tv_never_fetches_the_url() {
    require_samples!("h264-1080p.mp4");
    let (_fake, c, rec) = setup(300, ffmpeg());
    c.cast(
        &mp4_media(),
        source(&sample("h264-1080p.mp4", false), 0.0),
        &CastPrefs::default(),
    )
    .unwrap();
    rec.wait("no_connection", |e| *e == Ev::NoConnection);
    thread::sleep(Duration::from_millis(300));
    assert_eq!(
        rec.events()
            .iter()
            .filter(|e| **e == Ev::NoConnection)
            .count(),
        1,
        "fires once per load"
    );
}

#[test]
fn watchdog_stays_quiet_when_the_tv_fetches_the_url() {
    require_samples!("h264-1080p.mp4");
    let (fake, c, rec) = setup(500, ffmpeg());
    c.cast(
        &mp4_media(),
        source(&sample("h264-1080p.mp4", false), 0.0),
        &CastPrefs::default(),
    )
    .unwrap();
    wait_actions(&fake, "set uri", |a| {
        a.iter().any(|x| x == "SetAVTransportURI")
    });
    let url = url_with(&set_uri_body(&fake), "/media/").unwrap();
    assert_eq!(get(&url, Some("bytes=0-9")).0, 206);
    thread::sleep(Duration::from_millis(900));
    assert!(!rec.has(|e| *e == Ev::NoConnection), "{:?}", rec.events());
}

#[test]
fn stop_returns_the_last_position_and_stops_the_tv() {
    require_samples!("h264-1080p.mp4");
    let (fake, c, rec) = setup(5000, ffmpeg());
    fake.state.lock().unwrap().rel_secs = 42;
    c.cast(
        &mp4_media(),
        source(&sample("h264-1080p.mp4", false), 0.0),
        &CastPrefs::default(),
    )
    .unwrap();
    rec.wait("position 42", |e| *e == Ev::Position(Some(42.0)));
    let stops_before = fake.actions().iter().filter(|a| *a == "Stop").count();
    assert_eq!(c.stop(), Some(42.0));
    wait_actions(&fake, "second stop", |a| {
        a.iter().filter(|x| *x == "Stop").count() > stops_before
    });
    // Nothing is playing any more: stopping again has no position.
    assert_eq!(c.stop(), None);
}

#[test]
fn controls_reach_the_tv_and_seek_is_remembered() {
    require_samples!("h264-1080p.mp4");
    let (fake, c, _rec) = setup(5000, ffmpeg());
    c.cast(
        &mp4_media(),
        source(&sample("h264-1080p.mp4", false), 0.0),
        &CastPrefs::default(),
    )
    .unwrap();
    wait_actions(&fake, "play", |a| a.iter().any(|x| x == "Play"));
    c.pause();
    wait_actions(&fake, "pause", |a| a.iter().any(|x| x == "Pause"));
    c.set_volume(35);
    wait_actions(&fake, "volume", |a| a.iter().any(|x| x == "SetVolume"));
    c.seek(25.0);
    wait_actions(&fake, "seek", |a| a.iter().any(|x| x == "Seek"));
    assert!(fake.body_of("Seek").pop().unwrap().contains("0:00:25"));
}

/// GETs the first `n` bytes of `url` (a TV that reads a little and goes away).
fn get_prefix(url: &str, range: Option<&str>, n: usize) -> (String, Vec<u8>) {
    let mut s = send_get(url, range);
    let mut raw = Vec::new();
    let mut chunk = [0u8; 65536];
    loop {
        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n")
            && raw.len() >= pos + 4 + n
        {
            let body = raw[pos + 4..pos + 4 + n].to_vec();
            return (String::from_utf8_lossy(&raw[..pos]).to_string(), body);
        }
        match s.read(&mut chunk) {
            Ok(0) | Err(_) => {
                let pos = raw
                    .windows(4)
                    .position(|w| w == b"\r\n\r\n")
                    .expect("no head");
                return (
                    String::from_utf8_lossy(&raw[..pos]).to_string(),
                    raw[pos + 4..].to_vec(),
                );
            }
            Ok(k) => raw.extend_from_slice(&chunk[..k]),
        }
    }
}

fn assert_ts_prefix(bytes: &[u8]) {
    assert_ts_sync(bytes, 10);
}

#[test]
fn remux_plan_is_served_as_a_live_mpeg_ts_with_the_live_features() {
    require_samples!("h264-1080p.mp4");
    let (fake, c, rec) = setup(5000, ffmpeg());
    // The fake TV accepts MP4, MKV, MP3 only: an AVI file needs a remux (video copied, audio kept).
    let mut avi = mp4_media();
    avi.container = Container::Avi;
    let observed = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen = observed.clone();
    let mut cfg = ControllerConfig::new(ffmpeg());
    cfg.on_ffmpeg = Some(FfmpegObserver(Arc::new(move |info| {
        seen.lock().unwrap().push(info.command_line.clone())
    })));
    let c2 = CastController::connect(renderer(&fake), cfg, rec.clone()).unwrap();
    drop(c);
    let file = sample("h264-1080p.mp4", false);
    let plan = c2
        .cast(&avi, source(&file, 0.0), &CastPrefs::default())
        .unwrap();
    assert_eq!(plan.mode, CastMode::Remux);
    assert_eq!(plan.container, Container::MpegTs);

    wait_actions(&fake, "stop, set uri, play", |a| {
        a.iter().any(|x| x == "Play")
    });
    let body = set_uri_body(&fake);
    assert!(body.contains("video/mpeg"), "{body}");
    assert!(
        body.contains("DLNA.ORG_PN=MPEG_TS_HD_NA;DLNA.ORG_OP=01;DLNA.ORG_CI=1"),
        "{body}"
    );
    assert!(body.contains("duration=&quot;0:00:30.000&quot;"), "{body}");
    assert!(
        !body.contains("size=&quot;"),
        "the length is an estimate and stays out of the metadata: {body}"
    );
    let url = url_with(&body, "/stream/").expect("stream URL in the request");
    assert!(url.ends_with(".ts"), "{url}");

    // The "TV" reads the stream: the full length is announced, the bytes are MPEG-TS, ffmpeg was started.
    let (head, bytes) = get_prefix(&url, None, 400_000);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    let announced: u64 = head
        .lines()
        .find_map(|l| l.strip_prefix("Content-Length: "))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(
        announced > std::fs::metadata(&file).unwrap().len(),
        "estimate {announced} must exceed the file size"
    );
    assert!(
        head.contains("contentFeatures.dlna.org: DLNA.ORG_PN=MPEG_TS_HD_NA;"),
        "{head}"
    );
    assert_ts_prefix(&bytes);
    // A seek: the byte of 15 s of 30 s. The hint of the controller makes ffmpeg start at exactly 20 s.
    c2.seek(20.0);
    let (head, bytes) = get_prefix(&url, Some(&format!("bytes={}-", announced / 2)), 200_000);
    assert!(head.starts_with("HTTP/1.1 206"), "{head}");
    assert_ts_prefix(&bytes);
    let lines = observed.lock().unwrap().clone();
    assert!(
        lines.iter().any(|l| !l.contains("-ss ")),
        "started from the beginning: {lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("-ss 20.000")),
        "seek hint used: {lines:?}"
    );
    assert!(lines.iter().all(|l| l.contains("-c:v copy")), "{lines:?}");
    assert!(!rec.has(|e| *e == Ev::NoConnection));
}

#[test]
fn convert_plan_is_served_live_with_a_hardware_encoder() {
    let Some(file) =
        Some(sample("hevc10-hdr10-2160p.mp4", false)).filter(|f| f.is_file() && ffmpeg().is_file())
    else {
        eprintln!("SKIPPED: ffmpeg or the sample is missing");
        return;
    };
    let caps = EncoderCaps::probe(&ffmpeg());
    if !caps.h264 {
        eprintln!("SKIPPED: no hardware H.264 encoder");
        return;
    }
    let fake = Fake::start_with_sink(SINK);
    let mut cfg = ControllerConfig::new(ffmpeg());
    cfg.encoders = caps;
    let c = CastController::connect(renderer(&fake), cfg, Arc::new(Rec::default())).unwrap();
    // HEVC 4K HDR is not in the cautious profile: converted to 1080p SDR.
    let mut hevc = mp4_media();
    hevc.duration = Some(15.0);
    hevc.audio = Vec::new();
    hevc.video = Some(VideoStream {
        codec: VideoCodec::Hevc,
        bit_depth: 10,
        hdr: Hdr::Hdr10,
        ..h264(3840, 2160)
    });
    let plan = c
        .cast(&hevc, source(&file, 0.0), &CastPrefs::default())
        .unwrap();
    assert_eq!(plan.mode, CastMode::Convert);
    wait_actions(&fake, "play", |a| a.iter().any(|x| x == "Play"));
    let body = set_uri_body(&fake);
    assert!(
        body.contains("video/mpeg") && body.contains("DLNA.ORG_PN=MPEG_TS_HD_NA"),
        "{body}"
    );
    let url = url_with(&body, "/stream/").expect("stream URL");
    let (head, bytes) = get_prefix(&url, None, 500_000);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert_ts_prefix(&bytes);
}

#[test]
fn audio_only_file_that_needs_a_remux_is_served_as_adts() {
    require_samples!("audio/no-cover.opus");
    let file = sample("audio/no-cover.opus", false);
    if !file.is_file() || !ffmpeg().is_file() {
        eprintln!("SKIPPED: ffmpeg or the sample is missing");
        return;
    }
    let (fake, c, _rec) = setup(5000, ffmpeg());
    let media = CastMedia {
        container: Container::Ogg,
        duration: Some(5.0),
        video: None,
        audio: vec![AudioStream {
            id: 1,
            ff_index: Some(0),
            codec: AudioCodec::Opus,
            channels: 2,
            default: true,
        }],
        subtitles: Vec::new(),
    };
    let plan = c
        .cast(&media, source(&file, 0.0), &CastPrefs::default())
        .unwrap();
    assert_eq!(plan.mode, CastMode::Remux);
    wait_actions(&fake, "play", |a| a.iter().any(|x| x == "Play"));
    let body = set_uri_body(&fake);
    assert!(
        body.contains("object.item.audioItem.musicTrack") && body.contains("audio/vnd.dlna.adts"),
        "{body}"
    );
    assert!(
        !body.contains("DLNA.ORG_PN=MPEG_TS"),
        "audio has no TS profile: {body}"
    );
    let url = url_with(&body, "/stream/").expect("stream URL");
    assert!(url.ends_with(".aac"), "{url}");
    let (head, bytes) = get_prefix(&url, None, 10_000);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(
        bytes[0] == 0xFF && bytes[1] & 0xF0 == 0xF0,
        "ADTS sync word"
    );
}

#[test]
fn burn_in_subtitles_are_not_offered_as_a_sidecar() {
    require_samples!("h264-1080p.mp4");
    let (fake, c, rec) = setup(5000, ffmpeg());
    let mut m = mp4_media();
    m.subtitles = vec![SubtitleStream {
        id: 1,
        ff_index: Some(2),
        codec: SubCodec::Pgs,
        external: false,
        external_path: None,
        default: false,
    }];
    let mut cfg = ControllerConfig::new(ffmpeg());
    cfg.encoders = EncoderCaps::new(HwSupport::H264_ONLY, HwSupport::NONE, HwSupport::NONE);
    let c2 = CastController::connect(renderer(&fake), cfg, rec.clone()).unwrap();
    drop(c);
    let plan = c2
        .cast(
            &m,
            source(&sample("h264-1080p.mp4", false), 0.0),
            &CastPrefs {
                sub_track: Some(1),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        (plan.mode, &plan.subtitles),
        (CastMode::Convert, &SubAction::BurnIn { track_id: 1 })
    );
    wait_actions(&fake, "play", |a| a.iter().any(|x| x == "Play"));
    assert!(!set_uri_body(&fake).contains("CaptionInfo"));
    assert!(
        !rec.has(|e| matches!(e, Ev::SubUnavailable(_))),
        "burn-in is not a subtitle failure: {:?}",
        rec.events()
    );
}

#[test]
fn a_stop_queued_behind_a_slow_command_still_reaches_the_tv_when_the_cast_is_closed() {
    require_samples!("h264-1080p.mp4");
    let (fake, c, _rec) = setup(5000, ffmpeg());
    c.cast(
        &mp4_media(),
        source(&sample("h264-1080p.mp4", false), 0.0),
        &CastPrefs::default(),
    )
    .unwrap();
    wait_actions(&fake, "play", |a| a.iter().any(|x| x == "Play"));
    let count = |what: &str| fake.actions().iter().filter(|a| *a == what).count();
    let (plays, stops) = (count("Play"), count("Stop"));
    // The TV takes its time to answer: the stop waits in the queue when the session is closed.
    *fake.play_delay.lock().unwrap() = Duration::from_millis(600);
    c.play();
    wait_actions(&fake, "second play", |a| {
        a.iter().filter(|x| *x == "Play").count() > plays
    });
    c.stop();
    c.disconnect();
    assert!(count("Stop") > stops, "{:?}", fake.actions());
    assert_eq!(fake.actions().last().map(String::as_str), Some("Stop"));
    assert_eq!(fake.state.lock().unwrap().transport, "STOPPED");
}

#[test]
fn disconnect_stops_the_tv_and_closes_the_controller() {
    require_samples!("h264-1080p.mp4");
    let (fake, c, _rec) = setup(5000, ffmpeg());
    c.cast(
        &mp4_media(),
        source(&sample("h264-1080p.mp4", false), 0.0),
        &CastPrefs::default(),
    )
    .unwrap();
    wait_actions(&fake, "play", |a| a.iter().any(|x| x == "Play"));
    let stops = fake.actions().iter().filter(|a| *a == "Stop").count();
    c.disconnect();
    assert!(
        fake.actions().iter().filter(|a| *a == "Stop").count() > stops,
        "the TV was stopped before shutting down"
    );
    assert_eq!(
        c.cast(
            &mp4_media(),
            source(&sample("h264-1080p.mp4", false), 0.0),
            &CastPrefs::default()
        )
        .unwrap_err(),
        CastError::Disconnected
    );
}

#[test]
fn audio_only_file_is_cast_directly_as_a_music_track_with_its_cover() {
    require_samples!("audio/cover-embedded.mp3");
    let file = sample("audio/cover-embedded.mp3", false);
    if !file.is_file() {
        eprintln!("SKIPPED: {} not found", file.display());
        return;
    }
    let media = CastMedia {
        container: Container::Mp3,
        duration: Some(10.0),
        video: None,
        audio: vec![AudioStream {
            id: 1,
            ff_index: Some(0),
            codec: AudioCodec::Mp3,
            channels: 2,
            default: true,
        }],
        subtitles: Vec::new(),
    };
    let (fake, c, _rec) = setup(5000, ffmpeg());
    let mut src = source(&file, 0.0);
    src.cover = Some((b"\xFF\xD8cover".to_vec(), "image/jpeg".into()));
    let plan = c.cast(&media, src, &CastPrefs::default()).unwrap();
    assert_eq!(plan.mode, CastMode::Direct);
    assert_eq!(
        plan.audio,
        lanterna_core::cast::AudioAction::Copy { track_id: 1 }
    );
    wait_actions(&fake, "set uri", |a| {
        a.iter().any(|x| x == "SetAVTransportURI")
    });
    let body = set_uri_body(&fake);
    assert!(body.contains("object.item.audioItem.musicTrack"), "{body}");
    assert!(body.contains("http-get:*:audio/mpeg:"), "{body}");
    let cover = url_with(&body, "/cover/").expect("cover URL in the DIDL");
    assert_eq!(get(&cover, None), (200, b"\xFF\xD8cover".to_vec()));
    let (status, bytes) = get(&url_with(&body, "/media/").unwrap(), None);
    assert_eq!((status, bytes), (200, std::fs::read(&file).unwrap()));
}

#[test]
fn closing_while_the_tv_loads_never_leaves_it_playing() {
    // Slow at taking the address, then slow at starting to play.
    for (set_uri, play) in [(700, 0), (0, 700), (0, 1400)] {
        let (fake, c, _rec) = setup(5000, PathBuf::new());
        fake.state.lock().unwrap().set_uri_delay = Duration::from_millis(set_uri);
        *fake.play_delay.lock().unwrap() = Duration::from_millis(play);
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("example.mp4");
        std::fs::write(&file, b"example video").unwrap();
        c.cast(&mp4_media(), source(&file, 0.0), &CastPrefs::default())
            .unwrap();
        let busy_with = if set_uri > 0 {
            "SetAVTransportURI"
        } else {
            "Play"
        };
        wait_actions(&fake, busy_with, |a| a.iter().any(|x| x == busy_with));
        c.disconnect();
        thread::sleep(Duration::from_millis(1000));
        assert_eq!(
            fake.actions().last().map(String::as_str),
            Some("Stop"),
            "{:?}",
            fake.actions()
        );
        assert_eq!(fake.state.lock().unwrap().transport, "STOPPED");
    }
}
