//! End-to-end tests of the DLNA control point against a fake renderer on 127.0.0.1.

use std::net::Ipv4Addr;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use lanterna_core::cast::dlna::{
    CastSession, Command, CommandKind, DidlItem, DlnaError, Renderer, SessionListener,
    TransportState, description, didl, ssdp,
};

mod common;
use common::poll::poll_until;
use common::*;

#[derive(Debug, Clone, PartialEq)]
enum Ev {
    State(TransportState),
    Position(Option<f64>, Option<f64>),
    Error(CommandKind, DlnaError),
    Loaded,
}

#[derive(Default)]
struct Rec(EventLog<(Instant, Ev)>);

impl Rec {
    fn events(&self) -> Vec<Ev> {
        self.0.snapshot().into_iter().map(|(_, e)| e).collect()
    }
    fn wait_for(&self, what: &str, f: impl Fn(&[Ev]) -> bool) {
        if poll_until(Duration::from_secs(8), Duration::from_millis(10), || {
            f(&self.events())
        }) {
            return;
        }
        panic!("timeout waiting for {what}; events: {:?}", self.events());
    }
    fn push(&self, e: Ev) {
        self.0.push((Instant::now(), e));
    }
}

impl SessionListener for Rec {
    fn state(&self, s: TransportState) {
        self.push(Ev::State(s));
    }
    fn position(&self, t: Option<f64>, d: Option<f64>) {
        self.push(Ev::Position(t, d));
    }
    fn error(&self, c: CommandKind, e: DlnaError) {
        self.push(Ev::Error(c, e));
    }
    fn loaded(&self) {
        self.push(Ev::Loaded);
    }
}

fn session(fake: &Fake) -> (CastSession, Arc<Rec>) {
    let rec = Arc::new(Rec::default());
    (CastSession::new(renderer(fake), rec.clone()), rec)
}

#[test]
fn description_and_renderer_calls() {
    let fake = Fake::start();
    let info = description::fetch(&fake.location(), "S", Duration::from_secs(5)).unwrap();
    assert_eq!(info.friendly_name, "Fake TV");
    assert_eq!(
        info.av_transport.control_url,
        format!("http://127.0.0.1:{}/avt", fake.port)
    );
    let r = Renderer::new(info);
    assert!(r.protocol_info().unwrap().contains("video/mp4"));
    assert_eq!(r.transport().unwrap(), TransportState::Stopped);
    r.set_uri("http://h/a?x=1&y=2", "<DIDL-Lite/>").unwrap();
    let body = &fake.body_of("SetAVTransportURI")[0];
    assert!(
        body.contains("<CurrentURI>http://h/a?x=1&amp;y=2</CurrentURI>"),
        "{body}"
    );
    assert!(body.contains("<CurrentURIMetaData>&lt;DIDL-Lite/&gt;</CurrentURIMetaData>"));
    assert!(body.contains("<InstanceID>0</InstanceID>"));
    r.play().unwrap();
    assert_eq!(r.transport().unwrap(), TransportState::Playing);
    r.seek(42.0).unwrap();
    assert!(fake.body_of("Seek")[0].contains("<Target>0:00:42</Target>"));
    let p = r.position().unwrap();
    assert_eq!((p.track_time, p.duration), (Some(42.0), Some(180.0)));
    r.pause().unwrap();
    assert_eq!(r.transport().unwrap(), TransportState::Paused);
    assert_eq!(r.volume().unwrap(), 20);
    r.set_volume(55).unwrap();
    assert_eq!(r.volume().unwrap(), 55);
    assert!(r.mute().unwrap());
    r.stop().unwrap();
}

#[test]
fn upnp_fault_is_typed() {
    let fake = Fake::start();
    fake.fault("Seek", 710, "Seek mode not supported");
    fake.fault("Stop", 701, "Transition not available");
    let r = renderer(&fake);
    assert_eq!(
        r.seek(5.0),
        Err(DlnaError::Upnp {
            code: 710,
            description: "Seek mode not supported".into()
        })
    );
    assert_eq!(
        r.stop(),
        Err(DlnaError::Upnp {
            code: 701,
            description: "Transition not available".into()
        })
    );
}

#[test]
fn rendering_control_missing_is_unsupported() {
    let fake = Fake::start();
    let mut info = description::fetch(&fake.location(), "", Duration::from_secs(5)).unwrap();
    info.rendering_control = None;
    assert!(matches!(
        Renderer::new(info).volume(),
        Err(DlnaError::Unsupported(_))
    ));
}

#[test]
fn load_sends_stop_set_uri_play_in_order_and_seeks() {
    let fake = Fake::start();
    // A fault on the initial Stop (701) must be ignored.
    fake.fault("Stop", 701, "Transition not available");
    let (s, rec) = session(&fake);
    let didl = didl::build(&DidlItem::video("T", "http://h/m.mp4", "video/mp4", "*"));
    s.load("http://h/m.mp4", &didl, Some(30.0));
    rec.wait_for("loaded and seek", |e| e.contains(&Ev::Loaded));
    poll_until(Duration::from_secs(5), Duration::from_millis(10), || {
        !fake.body_of("Seek").is_empty()
    });
    assert_eq!(
        fake.actions(),
        ["Stop", "SetAVTransportURI", "Play", "Seek"]
    );
    let uri = &fake.body_of("SetAVTransportURI")[0];
    assert!(uri.contains("<CurrentURI>http://h/m.mp4</CurrentURI>"));
    assert!(
        uri.contains("&lt;DIDL-Lite") && uri.contains("&lt;dc:title&gt;T&lt;/dc:title&gt;"),
        "{uri}"
    );
    assert!(fake.body_of("Seek")[0].contains("<Target>0:00:30</Target>"));
    assert!(
        !rec.events().iter().any(|e| matches!(e, Ev::Error(..))),
        "{:?}",
        rec.events()
    );
}

#[test]
fn slow_play_does_not_block_and_events_flow() {
    let fake = Fake::start();
    *fake.play_delay.lock().unwrap() = Duration::from_secs(3);
    let (s, rec) = session(&fake);
    let t0 = Instant::now();
    s.load("http://h/m.mp4", "<DIDL-Lite/>", None);
    s.seek(1.0);
    s.set_volume(10);
    assert!(
        t0.elapsed() < Duration::from_millis(100),
        "the caller was blocked for {:?}",
        t0.elapsed()
    );
    rec.wait_for("transitioning", |e| {
        e.contains(&Ev::State(TransportState::Transitioning))
    });
    assert!(
        !rec.events().contains(&Ev::Loaded),
        "Play has not answered yet"
    );
    rec.wait_for("loaded", |e| e.contains(&Ev::Loaded));
    assert!(t0.elapsed() >= Duration::from_secs(3));
    rec.wait_for("playing and position", |e| {
        e.contains(&Ev::State(TransportState::Playing))
            && e.iter()
                .any(|x| matches!(x, Ev::Position(_, Some(d)) if *d == 180.0))
    });
    // State events only on change.
    let states: Vec<_> = rec
        .events()
        .into_iter()
        .filter_map(|e| if let Ev::State(s) = e { Some(s) } else { None })
        .collect();
    assert!(states.windows(2).all(|w| w[0] != w[1]), "{states:?}");
}

#[test]
fn queued_seeks_are_coalesced() {
    let fake = Fake::start();
    *fake.play_delay.lock().unwrap() = Duration::from_millis(600);
    let (s, rec) = session(&fake);
    s.load("http://h/m.mp4", "<DIDL-Lite/>", None);
    thread::sleep(Duration::from_millis(100)); // the worker is now inside Play
    for t in [10.0, 20.0, 30.0, 40.0] {
        s.seek(t);
    }
    poll_until(Duration::from_secs(5), Duration::from_millis(10), || {
        !fake.body_of("Seek").is_empty()
    });
    thread::sleep(Duration::from_millis(300));
    let seeks = fake.body_of("Seek");
    assert_eq!(seeks.len(), 1, "{seeks:?}");
    assert!(seeks[0].contains("<Target>0:00:40</Target>"));
    assert!(!rec.events().iter().any(|e| matches!(e, Ev::Error(..))));
}

#[test]
fn errors_reach_the_listener_with_the_command() {
    let fake = Fake::start();
    fake.fault("SetAVTransportURI", 716, "Resource not found");
    fake.fault("Seek", 710, "Seek mode not supported");
    let (s, rec) = session(&fake);
    s.load("http://h/gone.mp4", "<DIDL-Lite/>", None);
    rec.wait_for("load error", |e| {
        e.contains(&Ev::Error(
            CommandKind::Load,
            DlnaError::Upnp {
                code: 716,
                description: "Resource not found".into(),
            },
        ))
    });
    assert!(
        !fake.actions().contains(&"Play".to_string()),
        "Play must not follow a failed SetAVTransportURI"
    );
    s.seek(5.0);
    rec.wait_for("seek error", |e| {
        e.iter().any(|x| {
            matches!(
                x,
                Ev::Error(CommandKind::Seek, DlnaError::Upnp { code: 710, .. })
            )
        })
    });
}

#[test]
fn pause_play_stop_and_volume_commands() {
    let fake = Fake::start();
    let (s, rec) = session(&fake);
    s.send(Command::Play);
    rec.wait_for("playing", |e| {
        e.contains(&Ev::State(TransportState::Playing))
    });
    s.pause();
    rec.wait_for("paused", |e| e.contains(&Ev::State(TransportState::Paused)));
    s.set_volume(77);
    s.stop();
    rec.wait_for("stopped again", |e| {
        e.iter()
            .filter(|x| **x == Ev::State(TransportState::Stopped))
            .count()
            >= 1
            && e.contains(&Ev::State(TransportState::Paused))
    });
    assert_eq!(s.renderer().volume().unwrap(), 77);
}

#[test]
fn shutdown_is_prompt_even_while_play_is_slow() {
    let fake = Fake::start();
    *fake.play_delay.lock().unwrap() = Duration::from_secs(4);
    let (s, rec) = session(&fake);
    s.load("http://h/m.mp4", "<DIDL-Lite/>", None);
    thread::sleep(Duration::from_millis(200));
    let t0 = Instant::now();
    s.shutdown();
    assert!(
        t0.elapsed() < Duration::from_millis(1500),
        "{:?}",
        t0.elapsed()
    );
    let n = rec.events().len();
    thread::sleep(Duration::from_millis(300));
    s.play(); // ignored after shutdown
    assert_eq!(rec.events().len(), n, "no events after shutdown");
}

#[test]
fn idle_session_drops_quickly() {
    let fake = Fake::start();
    let (s, _rec) = session(&fake);
    let t0 = Instant::now();
    drop(s);
    assert!(
        t0.elapsed() < Duration::from_millis(500),
        "{:?}",
        t0.elapsed()
    );
}

#[test]
fn a_load_replaced_meanwhile_is_not_an_error_but_the_current_one_is() {
    let fake = Fake::start();
    fake.state.lock().unwrap().set_uri_delay = Duration::from_millis(300);
    fake.fault("SetAVTransportURI", 716, "Resource not found");
    let (s, rec) = session(&fake);
    s.load("http://h/1", "<DIDL-Lite/>", None);
    thread::sleep(Duration::from_millis(100)); // the first one is on its way to the TV
    s.load("http://h/2", "<DIDL-Lite/>", None);
    let load_errors = |e: &[Ev]| {
        e.iter()
            .filter(|x| matches!(x, Ev::Error(CommandKind::Load, _)))
            .count()
    };
    rec.wait_for("the failure of the current load", |e| load_errors(e) >= 1);
    thread::sleep(Duration::from_millis(400));
    assert_eq!(load_errors(&rec.events()), 1, "{:?}", rec.events());
    assert_eq!(fake.body_of("SetAVTransportURI").len(), 2);
}

#[test]
fn unreachable_renderer_keeps_reporting_poll_errors() {
    let fake = Fake::start();
    let mut r = renderer(&fake);
    r.request_timeout = Duration::from_millis(500);
    drop(fake);
    thread::sleep(Duration::from_millis(100));
    let rec = Arc::new(Rec::default());
    let s = CastSession::new(r, rec.clone());
    let poll_errors = |e: &[Ev]| {
        e.iter()
            .filter(|x| matches!(x, Ev::Error(CommandKind::Poll, _)))
            .count()
    };
    // Each wait_for has its own deadline: the second error comes 3 failed polls after the first.
    rec.wait_for("a first poll error", |e| poll_errors(e) >= 1);
    rec.wait_for("a second poll error", |e| poll_errors(e) >= 2);
    drop(s);
}

/// Manual: finds the renderers on the LAN. `LANTERNA_LOCAL_IP` overrides the default adapter address.
/// Run with `cargo test -p lanterna-core --test dlna real_lg_discovery -- --ignored --nocapture`.
#[test]
#[ignore = "needs a real renderer on the LAN"]
fn real_lg_discovery() {
    let ip: Ipv4Addr = std::env::var("LANTERNA_LOCAL_IP")
        .unwrap_or_else(|_| "192.168.50.218".into())
        .parse()
        .expect("LANTERNA_LOCAL_IP");
    let found = ssdp::discover(&[ip], Duration::from_secs(4));
    println!("{} renderer(s) answered from {ip}", found.len());
    for d in &found {
        println!(
            "- {} server={:?} usn={} from={}",
            d.location, d.server, d.usn, d.from
        );
        match description::fetch(&d.location, &d.server, Duration::from_secs(5)) {
            Ok(info) => {
                println!(
                    "  {} / {} / {} {} / {}",
                    info.friendly_name,
                    info.manufacturer,
                    info.model_name,
                    info.model_number,
                    info.model_description
                );
                println!("  AVTransport {}", info.av_transport.control_url);
                let r = Renderer::new(info);
                match r.protocol_info() {
                    Ok(sink) => println!("  sink entries: {}", sink.split(',').count()),
                    Err(e) => println!("  GetProtocolInfo failed: {e}"),
                }
                println!("  transport: {:?}", r.transport());
            }
            Err(e) => println!("  description failed: {e}"),
        }
    }
    assert!(
        !found.is_empty(),
        "no renderer answered (check the firewall and the local IP)"
    );
}
