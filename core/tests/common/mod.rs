//! Shared test helpers: repository paths, libmpv lookup, polling, and a fake DLNA MediaRenderer on
//! 127.0.0.1. Each test target compiles its own copy and uses a part of it.

#![allow(dead_code)]

pub mod formats;
pub mod http;
pub mod mpv;
pub mod paths;
pub mod poll;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use lanterna_core::cast::dlna::Renderer;

pub const DEFAULT_SINK: &str = "http-get:*:video/mp4:*,http-get:*:audio/mpeg:*";

#[derive(Default)]
pub struct FakeState {
    pub transport: String,
    pub rel_secs: u32,
    pub volume: u32,
    pub log: Vec<(String, String)>,
    /// Time `SetAVTransportURI` takes to answer.
    pub set_uri_delay: Duration,
    /// Time `Stop` takes to answer.
    pub stop_delay: Duration,
}

pub struct Fake {
    pub port: u16,
    pub state: Arc<Mutex<FakeState>>,
    pub play_delay: Arc<Mutex<Duration>>,
    pub faults: Arc<Mutex<HashMap<String, (u32, String)>>>,
    pub stop: Arc<AtomicBool>,
    /// `Sink` list answered by `GetProtocolInfo`.
    pub sink: Arc<Mutex<String>>,
}

impl Fake {
    pub fn start() -> Fake {
        Fake::start_with_sink(DEFAULT_SINK)
    }

    /// A fake renderer whose `GetProtocolInfo` answers `sink`.
    pub fn start_with_sink(sink: &str) -> Fake {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let fake = Fake {
            port,
            state: Arc::new(Mutex::new(FakeState {
                transport: "STOPPED".into(),
                volume: 20,
                ..Default::default()
            })),
            play_delay: Arc::new(Mutex::new(Duration::ZERO)),
            faults: Arc::new(Mutex::new(HashMap::new())),
            stop: Arc::new(AtomicBool::new(false)),
            sink: Arc::new(Mutex::new(sink.to_string())),
        };
        let (state, delay, faults, stop, sink) = (
            fake.state.clone(),
            fake.play_delay.clone(),
            fake.faults.clone(),
            fake.stop.clone(),
            fake.sink.clone(),
        );
        thread::spawn(move || {
            for conn in listener.incoming() {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(conn) = conn else { continue };
                let (state, delay, faults, sink) =
                    (state.clone(), delay.clone(), faults.clone(), sink.clone());
                thread::spawn(move || handle(conn, port, state, delay, faults, sink));
            }
        });
        fake
    }

    pub fn location(&self) -> String {
        format!("http://127.0.0.1:{}/desc.xml", self.port)
    }

    pub fn actions(&self) -> Vec<String> {
        self.state
            .lock()
            .unwrap()
            .log
            .iter()
            .map(|(a, _)| a.clone())
            .collect()
    }

    pub fn body_of(&self, action: &str) -> Vec<String> {
        self.state
            .lock()
            .unwrap()
            .log
            .iter()
            .filter(|(a, _)| a == action)
            .map(|(_, b)| b.clone())
            .collect()
    }

    pub fn fault(&self, action: &str, code: u32, desc: &str) {
        self.faults
            .lock()
            .unwrap()
            .insert(action.into(), (code, desc.into()));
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
        format!(
            "<service><serviceType>urn:schemas-upnp-org:service:{name}:1</serviceType><controlURL>{path}</controlURL></service>"
        )
    };
    format!(
        "<?xml version=\"1.0\"?><root xmlns=\"urn:schemas-upnp-org:device-1-0\"><device><friendlyName>Fake TV</friendlyName>\
         <manufacturer>Acme</manufacturer><modelName>F1</modelName><UDN>uuid:fake</UDN><serviceList>{}{}{}</serviceList></device></root>",
        svc("AVTransport", "/avt"),
        svc("RenderingControl", "/rc"),
        svc("ConnectionManager", "/cm")
    )
}

/// What a test listener heard, in order: appended from the library's threads, read from the test thread.
pub struct EventLog<E>(Mutex<Vec<E>>);

impl<E> Default for EventLog<E> {
    fn default() -> Self {
        EventLog(Mutex::new(Vec::new()))
    }
}

impl<E: Clone> EventLog<E> {
    pub fn push(&self, event: E) {
        self.0.lock().unwrap().push(event);
    }

    pub fn snapshot(&self) -> Vec<E> {
        self.0.lock().unwrap().clone()
    }
}

/// Checks the 0x47 sync byte at the start of every complete 188-byte MPEG-TS packet of `bytes`, which
/// must hold at least `min_packets` of them.
pub fn assert_ts_sync(bytes: &[u8], min_packets: usize) {
    assert!(
        bytes.len() >= 188 * min_packets,
        "only {} bytes",
        bytes.len()
    );
    for (i, packet) in bytes.as_chunks::<188>().0.iter().enumerate() {
        assert_eq!(packet[0], 0x47, "no sync byte at packet {i}");
    }
}

pub fn arg(body: &str, name: &str) -> Option<String> {
    let open = format!("<{name}>");
    let i = body.find(&open)? + open.len();
    let j = body[i..].find(&format!("</{name}>"))? + i;
    Some(body[i..j].to_string())
}

fn respond(conn: &mut TcpStream, status: &str, body: &str) {
    let _ = write!(
        conn,
        "HTTP/1.1 {status}\r\nContent-Type: text/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

fn envelope(service: &str, action: &str, out: &str) -> String {
    format!(
        "<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body><u:{action}Response xmlns:u=\"{service}\">{out}</u:{action}Response></s:Body></s:Envelope>"
    )
}

fn handle(
    mut conn: TcpStream,
    port: u16,
    state: Arc<Mutex<FakeState>>,
    delay: Arc<Mutex<Duration>>,
    faults: Arc<Mutex<HashMap<String, (u32, String)>>>,
    sink: Arc<Mutex<String>>,
) {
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
            let len = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length:"))
                .and_then(|v| v.trim().parse::<usize>().ok())
                .unwrap_or(0);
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
        return if path == "/desc.xml" {
            respond(&mut conn, "200 OK", &description_xml())
        } else {
            respond(&mut conn, "404 Not Found", "")
        };
    }
    let soap_action = head
        .lines()
        .find_map(|l| l.strip_prefix("SOAPAction: "))
        .unwrap_or("")
        .trim_matches('"')
        .to_string();
    let (service, action) = soap_action.split_once('#').unwrap();
    let (service, action) = (service.to_string(), action.to_string());
    let _ = port;
    if action != "GetTransportInfo" && action != "GetPositionInfo" {
        state
            .lock()
            .unwrap()
            .log
            .push((action.clone(), body.clone()));
    }
    if action == "Stop" {
        let d = state.lock().unwrap().stop_delay;
        thread::sleep(d);
    }
    if action == "SetAVTransportURI" {
        let d = state.lock().unwrap().set_uri_delay;
        thread::sleep(d);
    }
    if let Some((code, desc)) = faults.lock().unwrap().get(&action).cloned() {
        let f = format!(
            "<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body><s:Fault><faultcode>s:Client</faultcode><faultstring>UPnPError</faultstring><detail><UPnPError xmlns=\"urn:schemas-upnp-org:control-1-0\"><errorCode>{code}</errorCode><errorDescription>{desc}</errorDescription></UPnPError></detail></s:Fault></s:Body></s:Envelope>"
        );
        return respond(&mut conn, "500 Internal Server Error", &f);
    }
    let out = match action.as_str() {
        "GetProtocolInfo" => format!("<Source></Source><Sink>{}</Sink>", sink.lock().unwrap()),
        "GetTransportInfo" => format!(
            "<CurrentTransportState>{}</CurrentTransportState><CurrentTransportStatus>OK</CurrentTransportStatus><CurrentSpeed>1</CurrentSpeed>",
            state.lock().unwrap().transport
        ),
        "GetPositionInfo" => {
            let s = state.lock().unwrap();
            format!(
                "<Track>1</Track><TrackDuration>0:03:00</TrackDuration><RelTime>0:{:02}:{:02}</RelTime><AbsTime>NOT_IMPLEMENTED</AbsTime>",
                s.rel_secs / 60,
                s.rel_secs % 60
            )
        }
        "GetVolume" => format!(
            "<CurrentVolume>{}</CurrentVolume>",
            state.lock().unwrap().volume
        ),
        "SetVolume" => {
            state.lock().unwrap().volume = arg(&body, "DesiredVolume").unwrap().parse().unwrap();
            String::new()
        }
        "GetMute" => "<CurrentMute>1</CurrentMute>".to_string(),
        "Play" => {
            state.lock().unwrap().transport = "LG_TRANSITIONING".into();
            // Copied, so that a test can change it while this waits.
            let d = *delay.lock().unwrap();
            thread::sleep(d);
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

pub fn renderer(fake: &Fake) -> Renderer {
    Renderer::connect(&fake.location(), "Fake/1.0", Duration::from_secs(5)).unwrap()
}
