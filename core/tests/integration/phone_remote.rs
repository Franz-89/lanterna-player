use crate::common::http::host_port;
use crate::common::mpv::run_mpv;
use crate::common::paths::sample_or_skip;
use crate::support::{open_and_wait, start, wait_for};
use lanterna_core::cast::http::LanHttp;
use lanterna_core::cast::http::remote::{
    RemoteCommand, RemoteControl, RemoteNetwork, RemotePage, RemoteState,
};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

fn remote(lan: Arc<LanHttp>) -> (RemoteControl, Receiver<()>) {
    let (wake, ready) = mpsc::channel();
    let remote = RemoteControl::start(
        lan,
        RemoteNetwork::new(Ipv4Addr::LOCALHOST, 8).unwrap(),
        RemotePage {
            language: "it".into(),
            strings: serde_json::json!({"title":"Telecomando"}),
            theme: String::new(),
        },
        move || {
            let _ = wake.send(());
        },
    )
    .unwrap();
    (remote, ready)
}

fn request(address: &str, request: &str) -> TcpStream {
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    stream
}

fn get(address: &str, target: &str, host: &str) -> TcpStream {
    request(
        address,
        &format!("GET {target} HTTP/1.1\r\nHost: {host}\r\n\r\n"),
    )
}

fn read(mut stream: TcpStream) -> String {
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}

fn post(address: &str, target: &str, json: &str, headers: &str) -> String {
    read(request(
        address,
        &format!(
            "POST {target}command HTTP/1.1\r\nHost: {address}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{headers}\r\n{json}",
            json.len()
        ),
    ))
}

fn sse(reader: &mut impl BufRead) -> serde_json::Value {
    let mut line = String::new();
    while reader.read_line(&mut line).unwrap() > 0 {
        if let Some(json) = line.strip_prefix("data: ") {
            return serde_json::from_str(json).unwrap();
        }
        line.clear();
    }
    panic!("expected state event");
}

#[test]
fn codes_hosts_methods_and_client_limits() {
    let (remote, _) = remote(Arc::new(LanHttp::default()));
    let (address, target) = host_port(&remote.address());
    let page = read(get(&address, &target, &address));
    assert!(page.starts_with("HTTP/1.1 200"));
    assert!(page.contains("Cache-Control: no-store"));
    assert!(page.contains("Referrer-Policy: no-referrer"));
    assert!(!page.contains("Access-Control-Allow-Origin"));
    assert!(read(get(&address, &format!("{target}config"), &address)).contains("Telecomando"));
    assert!(read(get(&address, "/", &address)).starts_with("HTTP/1.1 404"));
    let wrong = "/r/00000000000000000000000000000000/";
    assert!(read(get(&address, wrong, &address)).starts_with("HTTP/1.1 404"));
    assert!(read(get(&address, &target, "example.test")).starts_with("HTTP/1.1 403"));
    assert!(read(get(&address, &format!("{target}command"), &address)).starts_with("HTTP/1.1 405"));
    let body = r#"{"command":"play_pause"}"#;
    assert!(
        post(&address, &target, body, "Origin: http://example.test\r\n")
            .starts_with("HTTP/1.1 403")
    );
    assert!(post(&address, wrong, body, "").starts_with("HTTP/1.1 404"));
    assert!(remote.take_commands().is_empty());
    let mut readers: Vec<_> = (0..4)
        .map(|_| {
            let mut reader = BufReader::new(get(&address, &format!("{target}events"), &address));
            sse(&mut reader);
            reader
        })
        .collect();
    assert_eq!(
        remote.clients(),
        vec![std::net::IpAddr::V4(Ipv4Addr::LOCALHOST)]
    );
    assert!(read(get(&address, &format!("{target}events"), &address)).starts_with("HTTP/1.1 503"));
    assert!(post(&address, &target, body, "").starts_with("HTTP/1.1 204"));
    assert_eq!(remote.take_commands(), vec![RemoteCommand::PlayPause]);
    for _ in 0..4 {
        assert!(read(get(&address, wrong, &address)).starts_with("HTTP/1.1 404"));
    }
    assert!(post(&address, wrong, body, "").starts_with("HTTP/1.1 429"));
    assert!(post(&address, &target, body, "").starts_with("HTTP/1.1 429"));
    assert!(remote.take_commands().is_empty());
    drop(remote);
    for reader in &mut readers {
        let mut line = String::new();
        assert!(reader.read_line(&mut line).is_ok_and(|n| n <= 1));
    }
    assert!(TcpStream::connect(&address).is_err());
}

#[test]
fn starts_with_a_new_code_and_refuses_other_local_destinations() {
    let lan = Arc::new(LanHttp::default());
    let (first, _) = remote(Arc::clone(&lan));
    let old = first.code().to_owned();
    drop(first);
    let (second, _) = remote(lan);
    assert_ne!(old, second.code());
    let (address, path) = host_port(&second.address());
    let wrong_address = address.replace("127.0.0.1", "127.0.0.2");
    // The alternate loopback destination reaches the wildcard socket but is outside the route scope.
    // macOS has no 127.0.0.2, so there the same refusal is checked through the Host header only.
    let connect_to = if cfg!(target_os = "macos") {
        &address
    } else {
        &wrong_address
    };
    assert!(read(get(connect_to, &path, &wrong_address)).starts_with("HTTP/1.1 403"));
    assert!(read(get(&address, &format!("/r/{old}/"), &address)).starts_with("HTTP/1.1 404"));
}

#[test]
fn phone_commands_change_libmpv_state_and_updates_stream_back() {
    if !sample_or_skip("multi-audio-subs.mkv", true) {
        return;
    }
    run_mpv(45, |dll| {
        let fixture = start(&dll, |config| {
            config.mpv_options.extend([
                ("vo".into(), "null".into()),
                ("ao".into(), "null".into()),
                ("pause".into(), "yes".into()),
            ]);
        });
        open_and_wait(&fixture, "multi-audio-subs.mkv");
        let player = &fixture.player;
        let (remote, wake) = remote(Arc::new(LanHttp::default()));
        let (address, target) = host_port(&remote.address());
        remote.publish(RemoteState::from_playback(&player.state()), 1);
        let mut events = BufReader::new(get(&address, &format!("{target}events"), &address));
        assert_eq!(sse(&mut events)["paused"], true);
        for json in [
            r#"{"command":"seek_to","value":6.0}"#,
            r#"{"command":"volume","value":39.0}"#,
            r#"{"command":"play_pause"}"#,
        ] {
            let issued = Instant::now();
            assert!(post(&address, &target, json, "").starts_with("HTTP/1.1 204"));
            assert!(
                issued.elapsed() < Duration::from_millis(200),
                "command dispatch stalled on loopback"
            );
            wake.recv_timeout(Duration::from_millis(200)).unwrap();
            match remote.take_commands().as_slice() {
                [RemoteCommand::SeekTo(value)] => player.seek_absolute(*value).unwrap(),
                [RemoteCommand::Volume(value)] => player.set_volume(*value).unwrap(),
                [RemoteCommand::PlayPause] => player.toggle_pause().unwrap(),
                other => panic!("unexpected command: {other:?}"),
            }
        }
        wait_for(5, "phone commands reflected by libmpv", || {
            let state = player.state();
            !state.paused && (state.volume - 39.0).abs() < 0.1 && state.position >= 5.9
        });
        remote.publish(RemoteState::from_playback(&player.state()), 1);
        let update = sse(&mut events);
        assert_eq!(update["volume"], 39.0);
        assert_eq!(update["paused"], false);
        assert!(update["position"].as_f64().unwrap() >= 5.9);
    });
}

#[test]
fn phones_connecting_and_leaving_are_reported_without_polling() {
    let (remote, _) = remote(Arc::new(LanHttp::default()));
    let (changes, seen) = mpsc::channel();
    remote.on_clients_changed(move || {
        let _ = changes.send(());
    });
    let (address, target) = host_port(&remote.address());
    let mut events = BufReader::new(get(&address, &format!("{target}events"), &address));
    sse(&mut events);
    seen.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(remote.clients().len(), 1);
    drop(events);
    seen.recv_timeout(Duration::from_secs(5)).unwrap();
    wait_for(5, "the phone to leave", || remote.clients().is_empty());
}

#[test]
fn a_command_made_for_an_earlier_file_never_reaches_the_next() {
    let (remote, _) = remote(Arc::new(LanHttp::default()));
    let (address, target) = host_port(&remote.address());
    remote.publish(RemoteState::default(), 1);
    let mut events = BufReader::new(get(&address, &format!("{target}events"), &address));
    assert_eq!(sse(&mut events)["file"], 1);
    let for_file = |file: &str| format!(r#"{{"command":"mute","file":{file}}}"#);
    assert!(post(&address, &target, &for_file("1"), "").starts_with("HTTP/1.1 204"));
    assert_eq!(remote.take_commands(), vec![RemoteCommand::Mute]);
    // The phone sent it before it heard of the next file.
    assert!(post(&address, &target, &for_file("1"), "").starts_with("HTTP/1.1 204"));
    remote.publish(RemoteState::default(), 2);
    assert!(remote.take_commands().is_empty());
    assert_eq!(sse(&mut events)["file"], 2);
    // An old page that does not name a file keeps working, and a bad name is refused.
    let old = r#"{"command":"mute"}"#;
    assert!(post(&address, &target, old, "").starts_with("HTTP/1.1 204"));
    assert_eq!(remote.take_commands(), vec![RemoteCommand::Mute]);
    assert!(post(&address, &target, &for_file(r#""2""#), "").starts_with("HTTP/1.1 400"));
}
