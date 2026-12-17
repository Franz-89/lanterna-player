//! End-to-end tests of the DLNA control point against a fake renderer on 127.0.0.1.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use lanterna_core::cast::dlna::{CastSession, Command, CommandKind, DidlItem, DlnaError, Renderer, SessionListener, TransportState, description, didl, ssdp};

#[derive(Default)]
struct FakeState {
    transport: String,
    rel_secs: u32,
    volume: u32,
    log: Vec<(String, String)>,
}

struct Fake {
    port: u16,
    state: Arc<Mutex<FakeState>>,
    play_delay: Arc<Mutex<Duration>>,
    faults: Arc<Mutex<HashMap<String, (u32, String)>>>,
    stop: Arc<AtomicBool>,
}

impl Fake {
    fn start() -> Fake {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let fake = Fake {
            port,
            state: Arc::new(Mutex::new(FakeState { transport: "STOPPED".into(), volume: 20, ..Default::default() })),
            play_delay: Arc::new(Mutex::new(Duration::ZERO)),
            faults: Arc::new(Mutex::new(HashMap::new())),
            stop: Arc::new(AtomicBool::new(false)),
        };
        let (state, delay, faults, stop) = (fake.state.clone(), fake.play_delay.clone(), fake.faults.clone(), fake.stop.clone());
        thread::spawn(move || {
            for conn in listener.incoming() {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(conn) = conn else { continue };
                let (state, delay, faults) = (state.clone(), delay.clone(), faults.clone());
                thread::spawn(move || handle(conn, port, state, delay, faults));
            }
        });
        fake
    }

    fn location(&self) -> String {
        format!("http://127.0.0.1:{}/desc.xml", self.port)
    }

    fn actions(&self) -> Vec<String> {
        self.state.lock().unwrap().log.iter().map(|(a, _)| a.clone()).collect()
    }

    fn body_of(&self, action: &str) -> Vec<String> {
        self.state.lock().unwrap().log.iter().filter(|(a, _)| a == action).map(|(_, b)| b.clone()).collect()
    }

    fn fault(&self, action: &str, code: u32, desc: &str) {
        self.faults.lock().unwrap().insert(action.into(), (code, desc.into()));
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port));
    }
}

fn description_xml() -> String {
    let svc = |name: &str, path: &str| {
        format!("<service><serviceType>urn:schemas-upnp-org:service:{name}:1</serviceType><controlURL>{path}</controlURL></service>")
    };
    format!(
        "<?xml version=\"1.0\"?><root xmlns=\"urn:schemas-upnp-org:device-1-0\"><device><friendlyName>Fake TV</friendlyName>\
         <manufacturer>Acme</manufacturer><modelName>F1</modelName><UDN>uuid:fake</UDN><serviceList>{}{}{}</serviceList></device></root>",
        svc("AVTransport", "/avt"),
        svc("RenderingControl", "/rc"),
        svc("ConnectionManager", "/cm")
    )
}

fn arg(body: &str, name: &str) -> Option<String> {
    let open = format!("<{name}>");
    let i = body.find(&open)? + open.len();
    let j = body[i..].find(&format!("</{name}>"))? + i;
    Some(body[i..j].to_string())
}

fn respond(conn: &mut TcpStream, status: &str, body: &str) {
    let _ = write!(conn, "HTTP/1.1 {status}\r\nContent-Type: text/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
}

fn envelope(service: &str, action: &str, out: &str) -> String {
    format!("<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body><u:{action}Response xmlns:u=\"{service}\">{out}</u:{action}Response></s:Body></s:Envelope>")
}

fn handle(mut conn: TcpStream, port: u16, state: Arc<Mutex<FakeState>>, delay: Arc<Mutex<Duration>>, faults: Arc<Mutex<HashMap<String, (u32, String)>>>) {
    let mut raw = Vec::new();
    let mut buf = [0u8; 8192];
    let (head_end, len) = loop {
        let Ok(n) = conn.read(&mut buf) else { return };
        if n == 0 {
            return;
        }
        raw.extend_from_slice(&buf[..n]);
        if let Some(i) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&raw[..i]).to_lowercase();
            let len = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(0);
            break (i + 4, len);
        }
    };
    while raw.len() < head_end + len {
        let Ok(n) = conn.read(&mut buf) else { return };
        if n == 0 {
            return;
        }
        raw.extend_from_slice(&buf[..n]);
    }
    let head = String::from_utf8_lossy(&raw[..head_end]).to_string();
    let body = String::from_utf8_lossy(&raw[head_end..head_end + len]).to_string();
    let mut first = head.lines().next().unwrap().split(' ');
    let (method, path) = (first.next().unwrap(), first.next().unwrap().to_string());
    if method == "GET" {
        return if path == "/desc.xml" { respond(&mut conn, "200 OK", &description_xml()) } else { respond(&mut conn, "404 Not Found", "") };
    }
    let soap_action = head.lines().find_map(|l| l.strip_prefix("SOAPAction: ")).unwrap_or("").trim_matches('"').to_string();
    let (service, action) = soap_action.split_once('#').unwrap();
    let (service, action) = (service.to_string(), action.to_string());
    let _ = port;
    if action != "GetTransportInfo" && action != "GetPositionInfo" {
        state.lock().unwrap().log.push((action.clone(), body.clone()));
    }
    if let Some((code, desc)) = faults.lock().unwrap().get(&action).cloned() {
        let f = format!("<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body><s:Fault><faultcode>s:Client</faultcode><faultstring>UPnPError</faultstring><detail><UPnPError xmlns=\"urn:schemas-upnp-org:control-1-0\"><errorCode>{code}</errorCode><errorDescription>{desc}</errorDescription></UPnPError></detail></s:Fault></s:Body></s:Envelope>");
        return respond(&mut conn, "500 Internal Server Error", &f);
    }
    let out = match action.as_str() {
        "GetProtocolInfo" => "<Source></Source><Sink>http-get:*:video/mp4:*,http-get:*:audio/mpeg:*</Sink>".to_string(),
        "GetTransportInfo" => format!(
            "<CurrentTransportState>{}</CurrentTransportState><CurrentTransportStatus>OK</CurrentTransportStatus><CurrentSpeed>1</CurrentSpeed>",
            state.lock().unwrap().transport
        ),
        "GetPositionInfo" => {
            let s = state.lock().unwrap();
            format!("<Track>1</Track><TrackDuration>0:03:00</TrackDuration><RelTime>0:00:{:02}</RelTime><AbsTime>NOT_IMPLEMENTED</AbsTime>", s.rel_secs)
        }
        "GetVolume" => format!("<CurrentVolume>{}</CurrentVolume>", state.lock().unwrap().volume),
        "SetVolume" => {
            state.lock().unwrap().volume = arg(&body, "DesiredVolume").unwrap().parse().unwrap();
            String::new()
        }
        "GetMute" => "<CurrentMute>1</CurrentMute>".to_string(),
        "Play" => {
            state.lock().unwrap().transport = "LG_TRANSITIONING".into();
            thread::sleep(*delay.lock().unwrap());
            state.lock().unwrap().transport = "PLAYING".into();
            String::new()
        }
        "Pause" => {
            state.lock().unwrap().transport = "PAUSED_PLAYBACK".into();
            String::new()
        }
        "Stop" => {
            state.lock().unwrap().transport = "STOPPED".into();
            String::new()
        }
        "Seek" => {
            let t = arg(&body, "Target").unwrap();
            state.lock().unwrap().rel_secs = t.rsplit(':').next().unwrap().parse().unwrap();
            String::new()
        }
        _ => String::new(),
    };
    respond(&mut conn, "200 OK", &envelope(&service, &action, &out));
}

fn renderer(fake: &Fake) -> Renderer {
    Renderer::connect(&fake.location(), "Fake/1.0", Duration::from_secs(5)).unwrap()
}

#[derive(Debug, Clone, PartialEq)]
enum Ev {
    State(TransportState),
    Position(Option<f64>, Option<f64>),
    Error(CommandKind, DlnaError),
    Loaded,
}

#[derive(Default)]
struct Rec(Mutex<Vec<(Instant, Ev)>>);

impl Rec {
    fn events(&self) -> Vec<Ev> {
        self.0.lock().unwrap().iter().map(|(_, e)| e.clone()).collect()
    }
    fn wait_for(&self, what: &str, f: impl Fn(&[Ev]) -> bool) {
        let end = Instant::now() + Duration::from_secs(8);
        while Instant::now() < end {
            if f(&self.events()) {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("timeout waiting for {what}; events: {:?}", self.events());
    }
    fn push(&self, e: Ev) {
        self.0.lock().unwrap().push((Instant::now(), e));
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
    assert_eq!(info.av_transport.control_url, format!("http://127.0.0.1:{}/avt", fake.port));
    let r = Renderer::new(info);
    assert!(r.protocol_info().unwrap().contains("video/mp4"));
    assert_eq!(r.transport().unwrap(), TransportState::Stopped);
    r.set_uri("http://h/a?x=1&y=2", "<DIDL-Lite/>").unwrap();
    let body = &fake.body_of("SetAVTransportURI")[0];
    assert!(body.contains("<CurrentURI>http://h/a?x=1&amp;y=2</CurrentURI>"), "{body}");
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
    assert_eq!(r.seek(5.0), Err(DlnaError::Upnp { code: 710, description: "Seek mode not supported".into() }));
    assert_eq!(r.stop(), Err(DlnaError::Upnp { code: 701, description: "Transition not available".into() }));
}

#[test]
fn rendering_control_missing_is_unsupported() {
    let fake = Fake::start();
    let mut info = description::fetch(&fake.location(), "", Duration::from_secs(5)).unwrap();
    info.rendering_control = None;
    assert!(matches!(Renderer::new(info).volume(), Err(DlnaError::Unsupported(_))));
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
    let end = Instant::now() + Duration::from_secs(5);
    while fake.body_of("Seek").is_empty() && Instant::now() < end {
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(fake.actions(), ["Stop", "SetAVTransportURI", "Play", "Seek"]);
    let uri = &fake.body_of("SetAVTransportURI")[0];
    assert!(uri.contains("<CurrentURI>http://h/m.mp4</CurrentURI>"));
    assert!(uri.contains("&lt;DIDL-Lite") && uri.contains("&lt;dc:title&gt;T&lt;/dc:title&gt;"), "{uri}");
    assert!(fake.body_of("Seek")[0].contains("<Target>0:00:30</Target>"));
    assert!(!rec.events().iter().any(|e| matches!(e, Ev::Error(..))), "{:?}", rec.events());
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
    assert!(t0.elapsed() < Duration::from_millis(100), "the caller was blocked for {:?}", t0.elapsed());
    rec.wait_for("transitioning", |e| e.contains(&Ev::State(TransportState::Transitioning)));
    assert!(!rec.events().contains(&Ev::Loaded), "Play has not answered yet");
    rec.wait_for("loaded", |e| e.contains(&Ev::Loaded));
    assert!(t0.elapsed() >= Duration::from_secs(3));
    rec.wait_for("playing and position", |e| {
        e.contains(&Ev::State(TransportState::Playing)) && e.iter().any(|x| matches!(x, Ev::Position(_, Some(d)) if *d == 180.0))
    });
    // State events only on change.
    let states: Vec<_> = rec.events().into_iter().filter_map(|e| if let Ev::State(s) = e { Some(s) } else { None }).collect();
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
    let end = Instant::now() + Duration::from_secs(5);
    while fake.body_of("Seek").is_empty() && Instant::now() < end {
        thread::sleep(Duration::from_millis(10));
    }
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
    rec.wait_for("load error", |e| e.contains(&Ev::Error(CommandKind::Load, DlnaError::Upnp { code: 716, description: "Resource not found".into() })));
    assert!(!fake.actions().contains(&"Play".to_string()), "Play must not follow a failed SetAVTransportURI");
    s.seek(5.0);
    rec.wait_for("seek error", |e| e.iter().any(|x| matches!(x, Ev::Error(CommandKind::Seek, DlnaError::Upnp { code: 710, .. }))));
}

#[test]
fn pause_play_stop_and_volume_commands() {
    let fake = Fake::start();
    let (s, rec) = session(&fake);
    s.send(Command::Play);
    rec.wait_for("playing", |e| e.contains(&Ev::State(TransportState::Playing)));
    s.pause();
    rec.wait_for("paused", |e| e.contains(&Ev::State(TransportState::Paused)));
    s.set_volume(77);
    s.stop();
    rec.wait_for("stopped again", |e| e.iter().filter(|x| **x == Ev::State(TransportState::Stopped)).count() >= 1 && e.contains(&Ev::State(TransportState::Paused)));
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
    assert!(t0.elapsed() < Duration::from_millis(1500), "{:?}", t0.elapsed());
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
    assert!(t0.elapsed() < Duration::from_millis(500), "{:?}", t0.elapsed());
}

#[test]
fn unreachable_renderer_reports_a_poll_error_once() {
    let fake = Fake::start();
    let mut r = renderer(&fake);
    r.request_timeout = Duration::from_millis(500);
    drop(fake);
    thread::sleep(Duration::from_millis(100));
    let rec = Arc::new(Rec::default());
    let s = CastSession::new(r, rec.clone());
    rec.wait_for("poll error", |e| e.iter().any(|x| matches!(x, Ev::Error(CommandKind::Poll, _))));
    drop(s);
}

/// Manual: finds the renderers on the LAN. `LANTERNA_LOCAL_IP` overrides the default adapter address.
/// Run with `cargo test -p lanterna-core --test dlna real_lg_discovery -- --ignored --nocapture`.
#[test]
#[ignore = "needs a real renderer on the LAN"]
fn real_lg_discovery() {
    let ip: Ipv4Addr = std::env::var("LANTERNA_LOCAL_IP").unwrap_or_else(|_| "192.168.50.218".into()).parse().expect("LANTERNA_LOCAL_IP");
    let found = ssdp::discover(&[ip], Duration::from_secs(4));
    println!("{} renderer(s) answered from {ip}", found.len());
    for d in &found {
        println!("- {} server={:?} usn={} from={}", d.location, d.server, d.usn, d.from);
        match description::fetch(&d.location, &d.server, Duration::from_secs(5)) {
            Ok(info) => {
                println!("  {} / {} / {} {} / {}", info.friendly_name, info.manufacturer, info.model_name, info.model_number, info.model_description);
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
    assert!(!found.is_empty(), "no renderer answered (check the firewall and the local IP)");
}
