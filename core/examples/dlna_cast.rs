//! Manual test tool: finds a DLNA renderer, serves a file to it and plays it.
//!
//! `cargo run -p lanterna-core --example dlna_cast -- <file> [--srt f] [--live] [--seek secs] [--name text] [--local-ip a.b.c.d]`
//!
//! Discovery sends the SSDP search from `--local-ip`, the address of the LAN adapter (default
//! `192.168.50.218`, the developer's PC; pass your own, because the default route may be a VPN). The first
//! renderer found is used, or the first whose name contains `--name`. The file goes out directly (original
//! file with byte ranges) or with `--live` as MPEG-TS made by `ffmpeg` on PATH. Prints the session events
//! for 20 seconds (a `--seek` is sent after 5 s), then stops the TV.

use std::net::Ipv4Addr;
use std::path::Path;
use std::sync::Arc;
use std::thread::sleep;
use std::time::{Duration, Instant};

use lanterna_core::cast::dlna::{CastSession, CommandKind, DidlItem, DlnaError, Renderer, SessionListener, TransportState, description, didl, ssdp};
use lanterna_core::cast::http::{CastServer, ServerConfig, SidecarSub, local_ip_towards};

mod support;
use support::{FfmpegTs, StderrLog, duration_of};

const FEATURES_FILE: &str = "DLNA.ORG_OP=01;DLNA.ORG_CI=0;DLNA.ORG_FLAGS=01700000000000000000000000000000";
const FEATURES_LIVE: &str = "DLNA.ORG_PN=MPEG_TS_HD_NA;DLNA.ORG_OP=01;DLNA.ORG_CI=1;DLNA.ORG_FLAGS=01700000000000000000000000000000";

struct Printer(Instant);

impl SessionListener for Printer {
    fn state(&self, s: TransportState) {
        println!("[{:6.2}s] state {s:?}", self.0.elapsed().as_secs_f64());
    }
    fn position(&self, t: Option<f64>, d: Option<f64>) {
        println!("[{:6.2}s] position {t:?} / {d:?}", self.0.elapsed().as_secs_f64());
    }
    fn error(&self, c: CommandKind, e: DlnaError) {
        println!("[{:6.2}s] ERROR {c:?}: {e}", self.0.elapsed().as_secs_f64());
    }
    fn loaded(&self) {
        println!("[{:6.2}s] loaded (the TV is playing)", self.0.elapsed().as_secs_f64());
    }
}

fn mime_of(path: &str) -> &'static str {
    match Path::new(path).extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("mkv") => "video/x-matroska",
        Some("avi") => "video/x-msvideo",
        Some("mov") => "video/quicktime",
        Some("webm") => "video/webm",
        Some("ts") | Some("m2ts") => "video/mpeg",
        Some("mp3") => "audio/mpeg",
        Some("flac") => "audio/flac",
        Some("m4a") => "audio/mp4",
        _ => "video/mp4",
    }
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn main() {
    log::set_logger(&StderrLog).expect("logger");
    log::set_max_level(log::LevelFilter::Info);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(file) = args.first().filter(|a| !a.starts_with("--")).cloned() else {
        eprintln!("usage: dlna_cast <file> [--srt f] [--live] [--seek secs] [--name text] [--local-ip a.b.c.d]");
        std::process::exit(2);
    };
    let live = args.iter().any(|a| a == "--live");
    let seek: Option<f64> = flag(&args, "--seek").map(|s| s.parse().expect("--seek seconds"));
    let name = flag(&args, "--name").map(|s| s.to_lowercase());
    let local: Ipv4Addr = flag(&args, "--local-ip").unwrap_or_else(|| "192.168.50.218".into()).parse().expect("--local-ip");
    let srt = flag(&args, "--srt").map(|p| SidecarSub { srt: std::fs::read(p).expect("srt file") });

    println!("searching from {local} ...");
    let mut found = None;
    for d in ssdp::discover(&[local], Duration::from_secs(4)) {
        match description::fetch(&d.location, &d.server, Duration::from_secs(5)) {
            Ok(info) => {
                println!("- {} ({} {}) at {}", info.friendly_name, info.manufacturer, info.model_name, d.location);
                if found.is_none() && name.as_ref().is_none_or(|n| info.friendly_name.to_lowercase().contains(n)) {
                    found = Some((d, info));
                }
            }
            Err(e) => println!("- {}: description failed: {e}", d.location),
        }
    }
    let Some((disc, info)) = found else {
        eprintln!("no matching renderer found");
        std::process::exit(1);
    };
    let renderer = Renderer::new(info);
    let sink = renderer.protocol_info().expect("GetProtocolInfo");
    let profile = renderer.info().profile(&sink);
    println!("using {}; sink has {} entries; containers {:?}", renderer.info().friendly_name, sink.split(',').count(), profile.containers);

    let bind_ip = local_ip_towards(disc.from).expect("local ip towards the TV");
    let server = CastServer::start(ServerConfig { bind_ip, allowed_peers: vec![disc.from] }).expect("server");
    let duration = duration_of(&file);
    let title = Path::new(&file).file_stem().and_then(|s| s.to_str()).unwrap_or("Lanterna").to_string();
    let mut item;
    if live {
        let d = duration.expect("--live needs ffprobe on PATH");
        let est_len = std::fs::metadata(&file).expect("file").len() + (d * 256_000.0 / 8.0) as u64;
        let url = server.set_live(Box::new(FfmpegTs { path: file.clone() }), "video/mpeg", est_len, d, srt);
        item = DidlItem::video(&title, &url, "video/mpeg", FEATURES_LIVE);
    } else {
        let mime = mime_of(&file);
        let url = server.set_file(&file, mime, srt);
        item = DidlItem::video(&title, &url, mime, FEATURES_FILE);
        item.size = std::fs::metadata(&file).ok().map(|m| m.len());
    }
    item.duration_secs = duration;
    item.subtitle_url = server.subtitle_url();
    println!("serving {} at {bind_ip}", item.url);

    let started = Instant::now();
    let session = CastSession::new(renderer, Arc::new(Printer(started)));
    session.load(&item.url, &didl::build(&item), None);
    let mut seeked = seek.is_none();
    while started.elapsed() < Duration::from_secs(20) {
        sleep(Duration::from_millis(100));
        if !seeked && started.elapsed() >= Duration::from_secs(5) {
            seeked = true;
            let t = seek.unwrap_or(0.0);
            println!("[{:6.2}s] seeking to {t}s", started.elapsed().as_secs_f64());
            if live {
                server.seek_hint(t);
            }
            session.seek(t);
        }
    }
    session.stop();
    sleep(Duration::from_secs(1));
    session.shutdown();
    server.stop();
}
