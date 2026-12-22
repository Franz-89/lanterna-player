use super::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

/// The tests share the process's one listener, which has room for one session at a time.
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

struct Watcher {
    commands: Mutex<mpsc::Sender<()>>,
    clients: Mutex<mpsc::Sender<()>>,
}

impl PhoneRemoteObserver for Watcher {
    fn commands_ready(&self) {
        let _ = self.commands.lock().unwrap().send(());
    }
    fn clients_changed(&self) {
        let _ = self.clients.lock().unwrap().send(());
    }
}

fn remote() -> (Arc<PhoneRemote>, Receiver<()>, Receiver<()>) {
    let (commands, commands_rx) = mpsc::channel();
    let (clients, clients_rx) = mpsc::channel();
    let watcher = Arc::new(Watcher {
        commands: Mutex::new(commands),
        clients: Mutex::new(clients),
    });
    (PhoneRemote::new(watcher), commands_rx, clients_rx)
}

fn page() -> PhonePage {
    PhonePage {
        language: "en".into(),
        words: vec![PhoneWord {
            name: "title".into(),
            text: "Phone remote control".into(),
        }],
        theme: "--text:rgba(1,2,3,1);".into(),
    }
}

fn input() -> PhoneInput {
    PhoneInput {
        title: "Episode".into(),
        has_media: true,
        loading: false,
        profile: default_media_profile_for_tests(),
        playback: PlaybackState {
            path: None,
            position: 12.0,
            duration: 600.0,
            paused: true,
            volume: 80.0,
            muted: false,
            speed: 1.0,
            audio_passthrough: false,
            address_seekable: false,
            address_preview: false,
            audio_track: Some(1),
            subtitle_track: None,
            secondary_subtitle_track: None,
            eof_reached: false,
            buffering: false,
            buffered: 0.0,
            slideshow: false,
            motion: false,
        },
        casting: false,
        passthrough: false,
        fullscreen: false,
        can_previous: false,
        can_next: true,
        audio: vec![PhoneTrack {
            id: 1,
            label: "English".into(),
        }],
        subtitles: Vec::new(),
        skip: PhoneSkipShown::Offer {
            kind: ChapterKind::Intro,
        },
        dialog_open: false,
    }
}

/// What a video offers.
fn default_media_profile_for_tests() -> MediaProfile {
    lc::MediaProfile::for_kind(lc::MediaKind::Video).into()
}

/// `host:port` and `/r/<code>/` of a pairing link.
fn split(address: &str) -> (String, String) {
    let rest = address.strip_prefix("http://").unwrap();
    let (host, path) = rest.split_once('/').unwrap();
    (host.to_owned(), format!("/{path}"))
}

fn request(host: &str, raw: &str) -> TcpStream {
    let mut stream = TcpStream::connect(host).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    stream.write_all(raw.as_bytes()).unwrap();
    stream
}

fn get(host: &str, target: &str) -> TcpStream {
    request(
        host,
        &format!("GET {target} HTTP/1.1\r\nHost: {host}\r\n\r\n"),
    )
}

fn read_all(mut stream: TcpStream) -> String {
    let mut out = String::new();
    stream.read_to_string(&mut out).unwrap();
    out
}

fn post(host: &str, target: &str, json: &str) -> String {
    read_all(request(
        host,
        &format!(
            "POST {target}command HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{json}",
            json.len()
        ),
    ))
}

fn event(reader: &mut impl BufRead) -> serde_json::Value {
    let mut line = String::new();
    while reader.read_line(&mut line).unwrap() > 0 {
        if let Some(json) = line.strip_prefix("data: ") {
            return serde_json::from_str(json).unwrap();
        }
        line.clear();
    }
    panic!("no state event");
}

/// The port is closed after a stop. Another test that starts a program at this very moment holds a copy of the
/// listening socket until the program runs, so a connection may still get through for an instant: nobody serves it.
fn assert_port_closes(host: &str, target: &str) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while let Ok(mut stream) = TcpStream::connect(host) {
        let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
        let _ = write!(stream, "GET {target} HTTP/1.1\r\nHost: {host}\r\n\r\n");
        let mut answer = [0; 1];
        assert!(
            !matches!(stream.read(&mut answer), Ok(n) if n > 0),
            "a stopped session answers"
        );
        assert!(Instant::now() < deadline, "the port stays open");
    }
}

#[test]
fn a_session_serves_the_page_refuses_a_wrong_code_and_closes_on_stop() {
    let _serial = serial();
    let (remote, _, _) = remote();
    assert!(!remote.is_on());
    let session = remote.start(page(), true).unwrap();
    assert!(remote.is_on());
    assert!(session.this_mac_only);
    let (host, target) = split(&session.address);
    assert!(host.starts_with("127.0.0.1:"));
    assert_eq!(target, format!("/r/{}/", session.code));
    assert!(read_all(get(&host, &target)).starts_with("HTTP/1.1 200"));
    let config = read_all(get(&host, &format!("{target}config")));
    assert!(config.contains("Phone remote control"));
    let wrong = "/r/00000000000000000000000000000000/";
    assert!(read_all(get(&host, wrong)).starts_with("HTTP/1.1 404"));
    assert!(remote.start(page(), true).is_err(), "one session at a time");
    remote.stop();
    assert!(!remote.is_on());
    assert_port_closes(&host, &target);
    // A new session has a new code.
    let again = remote.start(page(), true).unwrap();
    assert_ne!(again.code, session.code);
    remote.stop();
}

#[test]
fn the_qr_code_is_the_one_of_the_shown_address() {
    let _serial = serial();
    let (remote, _, _) = remote();
    let session = remote.start(page(), true).unwrap();
    let qr = session.qr.unwrap();
    let expected = qr::encode(&session.address).unwrap();
    assert_eq!(qr.size as usize, qr::SIZE);
    let flat: Vec<bool> = expected
        .iter()
        .flat_map(|row| row.iter().copied())
        .collect();
    assert_eq!(qr.modules, flat);
    assert!(!session.address.contains('?'));
    assert!(!session.address.contains('@'));
    remote.stop();
}

#[test]
fn state_reaches_the_phone_and_commands_reach_the_app() {
    let _serial = serial();
    let (remote, commands, clients) = remote();
    let session = remote.start(page(), true).unwrap();
    let (host, target) = split(&session.address);
    remote.publish(input(), Some(1));
    let mut events = BufReader::new(get(&host, &format!("{target}events")));
    let first = event(&mut events);
    assert_eq!(first["title"], "Episode");
    assert_eq!(first["skip"], "intro");
    assert_eq!(first["volume_max"], 130.0);
    clients.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(remote.clients(), vec!["127.0.0.1".to_owned()]);
    let mut moved = input();
    moved.playback.position = 40.0;
    moved.playback.paused = false;
    remote.publish(moved, Some(1));
    let update = event(&mut events);
    assert_eq!(update["position"], 40.0);
    assert_eq!(update["paused"], false);
    for (json, expected) in [
        (r#"{"command":"play_pause"}"#, PhoneCommand::PlayPause),
        (
            r#"{"command":"seek_to","value":6.0}"#,
            PhoneCommand::SeekTo { secs: 6.0 },
        ),
        (
            r#"{"command":"volume","value":39.0}"#,
            PhoneCommand::Volume { percent: 39.0 },
        ),
        (r#"{"command":"next"}"#, PhoneCommand::Next),
        (
            r#"{"command":"audio","value":1}"#,
            PhoneCommand::Audio { id: 1 },
        ),
        (r#"{"command":"skip"}"#, PhoneCommand::Skip),
    ] {
        assert!(post(&host, &target, json).starts_with("HTTP/1.1 204"));
        commands.recv_timeout(Duration::from_millis(500)).unwrap();
        assert_eq!(remote.take_commands(), vec![expected]);
    }
    // A value out of range is refused by the core.
    assert!(
        post(&host, &target, r#"{"command":"volume","value":500.0}"#).starts_with("HTTP/1.1 400")
    );
    assert!(remote.take_commands().is_empty());
    drop(events);
    clients.recv_timeout(Duration::from_secs(5)).unwrap();
    remote.stop();
}

#[test]
fn a_thumbnail_is_wanted_only_for_the_current_file_and_session() {
    let _serial = serial();
    let (remote, _, _) = remote();
    assert!(!remote.thumbnail_wanted(1));
    remote.start(page(), true).unwrap();
    assert_eq!(remote.publish(input(), Some(30)), 1);
    assert_eq!(remote.publish(input(), Some(30)), 1);
    assert_eq!(remote.publish(input(), Some(31)), 2);
    assert_eq!(remote.publish(input(), Some(32)), 3);
    assert!(remote.thumbnail_wanted(3));
    assert!(!remote.thumbnail_wanted(2));
    let png = tempfile::Builder::new().suffix(".png").tempfile().unwrap();
    std::fs::write(png.path(), b"\x89PNG\r\n\x1a\n0000").unwrap();
    assert!(remote.publish_thumbnail(3, png.path().to_string_lossy().into_owned()));
    assert!(!remote.publish_thumbnail(2, png.path().to_string_lossy().into_owned()));
    remote.stop();
    assert!(!remote.thumbnail_wanted(3));
}

#[test]
fn commands_are_judged_by_the_core_for_the_file_the_phones_saw() {
    let (remote, _, _) = remote();
    remote.publish(input(), Some(7));
    let mute = PhoneCommand::Mute;
    assert_eq!(remote.allow(mute, input(), Some(7)), Some(mute));
    assert_eq!(
        remote.allow(mute, input(), Some(8)),
        None,
        "another file is open now"
    );
    assert_eq!(remote.allow(mute, input(), None), None);
    assert_eq!(
        remote.allow(PhoneCommand::Volume { percent: 500.0 }, input(), Some(7)),
        Some(PhoneCommand::Volume { percent: 130.0 })
    );
    let mut sheet = input();
    sheet.dialog_open = true;
    assert_eq!(
        remote.allow(PhoneCommand::Next, sheet.clone(), Some(7)),
        None
    );
    assert_eq!(remote.allow(mute, sheet, Some(7)), Some(mute));
    let mut loading = input();
    loading.loading = true;
    assert_eq!(remote.allow(mute, loading, Some(7)), None);
    remote.stop();
    assert_eq!(
        remote.allow(mute, input(), Some(7)),
        None,
        "a new session shows nothing yet"
    );
}

#[test]
fn this_mac_lists_its_subnets_without_failing() {
    for (address, prefix) in local_subnets() {
        assert!(address.is_private());
        assert!((1..=32).contains(&prefix), "{address}/{prefix}");
    }
}
