//! Manual test tool: finds a DLNA renderer, serves a file to it and plays it.
//!
//! `cargo run -p lanterna-core --example dlna_cast -- <file> [--srt f] [--live] [--seek secs] [--name text] [--local-ip a.b.c.d]`
//!
//! With `--controller` the file is opened in a headless `Player` (libmpv from `vendor/libmpv`, or `LANTERNA_MPV_DLL`), described to the
//! compatibility table and cast by `CastController`: `<file> --controller [--audio mpv-track-id] [--sub mpv-track-id]
//! [--ffmpeg path] [--quality auto|720|1080|2160] [--seek secs] [--name text] [--local-ip a.b.c.d]`. Without
//! `--audio`/`--sub` the tracks mpv selected are used. The encoders of this PC are probed first; the plan and the
//! `ffmpeg` command line of every stream start (the TV can open several, on seeks) are printed. It prints the plan and the events for 20 s, seeks after 5 s, then stops and prints the position.
//!
//! Discovery sends the SSDP search from `--local-ip`, the address of the LAN adapter (default
//! `192.168.50.218`, the developer's PC; pass your own, because the default route may be a VPN). The first
//! renderer found is used, or the first whose name contains `--name`. The file goes out directly (original
//! file with byte ranges) or with `--live` as MPEG-TS made by `ffmpeg` on PATH. Prints the session events
//! for 20 seconds (a `--seek` is sent after 5 s), then stops the TV.

use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant};

use lanterna_core::cast::dlna::{
    CastSession, CommandKind, DidlItem, DlnaError, Renderer, SessionListener, TransportState,
    description, didl, ssdp,
};
use lanterna_core::cast::http::{CastServer, ServerConfig, SidecarSub, local_ip_towards};
use lanterna_core::cast::{
    CastController, CastListener, CastPrefs, CastSource, ControllerConfig, EncoderCaps,
    FfmpegObserver, Quality,
};
use lanterna_core::{EndReason, MediaInfo, PlaybackState, Player, PlayerConfig, PlayerListener};

mod support;
use support::{FfmpegTs, StderrLog, duration_of};

const FEATURES_FILE: &str =
    "DLNA.ORG_OP=01;DLNA.ORG_CI=0;DLNA.ORG_FLAGS=01700000000000000000000000000000";
const FEATURES_LIVE: &str = "DLNA.ORG_PN=MPEG_TS_HD_NA;DLNA.ORG_OP=01;DLNA.ORG_CI=1;DLNA.ORG_FLAGS=01700000000000000000000000000000";

/// Prints what the TV reports, each line stamped with the time since the example started.
struct Printer(Instant);

impl Printer {
    fn say(&self, text: String) {
        println!("[{:6.2}s] {text}", self.0.elapsed().as_secs_f64());
    }
}

impl SessionListener for Printer {
    fn state(&self, s: TransportState) {
        self.say(format!("state {s:?}"));
    }
    fn position(&self, t: Option<f64>, d: Option<f64>) {
        self.say(format!("position {t:?} / {d:?}"));
    }
    fn error(&self, c: CommandKind, e: DlnaError) {
        self.say(format!("ERROR {c:?}: {e}"));
    }
    fn loaded(&self) {
        self.say("loaded (the TV is playing)".into());
    }
}

impl CastListener for Printer {
    fn state(&self, s: TransportState) {
        self.say(format!("state {s:?}"));
    }
    fn position(&self, t: Option<f64>, d: Option<f64>) {
        self.say(format!("position {t:?} / {d:?}"));
    }
    fn loaded(&self) {
        self.say("loaded (the TV is playing)".into());
    }
    fn error(&self, c: CommandKind, e: DlnaError) {
        self.say(format!("ERROR {c:?}: {e}"));
    }
    fn subtitle_unavailable(&self, reason: String) {
        self.say(format!("SUBTITLE UNAVAILABLE: {reason}"));
    }
    fn no_connection(&self) {
        self.say(
            "NO CONNECTION: the TV has not asked the server for the file (firewall or network?)"
                .into(),
        );
    }
}

/// Headless player events: only the load matters here.
#[derive(Default)]
struct LoadFlag(AtomicBool);

impl PlayerListener for LoadFlag {
    fn on_state_changed(&self, _state: PlaybackState) {}
    fn on_file_loaded(&self, _info: MediaInfo) {
        self.0.store(true, Ordering::SeqCst);
    }
    fn on_end_of_file(&self, _reason: EndReason) {}
    fn on_error(&self, message: String) {
        eprintln!("player error: {message}");
    }
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("core/ has a parent")
        .to_path_buf()
}

/// `--controller`: the file goes through the real chain (mpv description, table, server, session).
fn run_controller(args: &[String], file: &str, info: description::RendererInfo, seek: Option<f64>) {
    let root = repo_root();
    let ffmpeg = flag(args, "--ffmpeg")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            if cfg!(windows) {
                root.join("vendor").join("libmpv").join("ffmpeg.exe")
            } else {
                PathBuf::from("ffmpeg")
            }
        });
    let data = std::env::temp_dir().join("lanterna-dlna-cast-example");
    std::fs::create_dir_all(&data).expect("data dir");
    let loaded = Arc::new(LoadFlag::default());
    // `LANTERNA_MPV_DLL` points at another libmpv (on Linux the distribution's `libmpv.so.2`).
    let mpv = std::env::var_os("LANTERNA_MPV_DLL")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("vendor").join("libmpv").join("libmpv-2.dll"));
    let player =
        Player::new(PlayerConfig::new(mpv, data), loaded.clone()).expect("headless player");
    player.open(Path::new(file)).expect("open");
    let t = Instant::now();
    while !loaded.0.load(Ordering::SeqCst) {
        assert!(
            t.elapsed() < Duration::from_secs(20),
            "the file did not load"
        );
        sleep(Duration::from_millis(20));
    }
    let media = player.cast_media().expect("cast_media");
    let track = |name: &str| {
        player
            .mpv_property(name)
            .ok()
            .and_then(|v| v.parse::<i64>().ok())
    };
    let id_flag = |name: &str| flag(args, name).map(|v| v.parse::<i64>().expect("track id"));
    let quality = match flag(args, "--quality").as_deref() {
        None | Some("auto") => Quality::Auto,
        Some("720") => Quality::P720,
        Some("1080") => Quality::P1080,
        Some("2160") => Quality::P2160,
        Some(other) => panic!("--quality takes auto, 720, 1080 or 2160, not {other}"),
    };
    let prefs = CastPrefs {
        quality,
        audio_track: id_flag("--audio").or_else(|| track("aid")),
        sub_track: id_flag("--sub").or_else(|| track("sid")),
        keep_sub_style: false,
    };
    println!("media: {media:?}");
    println!("prefs: {prefs:?}");

    let started = Instant::now();
    let probe_started = Instant::now();
    let encoders = EncoderCaps::probe(&ffmpeg);
    println!(
        "encoders ({:.2}s): {encoders:?}",
        probe_started.elapsed().as_secs_f64()
    );
    let mut config = ControllerConfig::new(ffmpeg);
    config.encoders = encoders;
    config.connect_timeout = Duration::from_secs(8);
    config.on_ffmpeg = Some(FfmpegObserver(Arc::new(move |info| {
        println!(
            "[{:6.2}s] ffmpeg ({:?}) from {:.2}s:\n  {}",
            started.elapsed().as_secs_f64(),
            info.pipeline,
            info.start,
            info.command_line
        );
    })));
    let controller =
        CastController::connect(Renderer::new(info), config, Arc::new(Printer(started)))
            .expect("connect");
    let title = Path::new(file)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Lanterna")
        .to_string();
    let source = CastSource {
        path: PathBuf::from(file),
        title,
        cover: None,
        start_at: 0.0,
    };
    match controller.cast(&media, source, &prefs) {
        Ok(plan) => {
            println!("plan: mode {:?}", plan.mode);
            println!(
                "  video {:?}\n  audio {:?}\n  subtitles {:?}\n  container {:?}",
                plan.video, plan.audio, plan.subtitles, plan.container
            );
            println!("  reasons {:?}", plan.reasons);
        }
        Err(e) => {
            eprintln!("cast failed: {e}");
            player.shutdown();
            std::process::exit(1);
        }
    }
    // The seek and the end count from the cast, not from the encoder probe (seconds with a busy CPU).
    let casted = Instant::now();
    let mut seeked = seek.is_none();
    while casted.elapsed() < Duration::from_secs(20) {
        sleep(Duration::from_millis(100));
        if !seeked && casted.elapsed() >= Duration::from_secs(5) {
            seeked = true;
            let t = seek.unwrap_or(0.0);
            println!("[{:6.2}s] seeking to {t}s", started.elapsed().as_secs_f64());
            controller.seek(t);
        }
    }
    let position = controller.stop();
    println!(
        "[{:6.2}s] stopped; last position {position:?}",
        started.elapsed().as_secs_f64()
    );
    sleep(Duration::from_secs(1));
    controller.disconnect();
    player.shutdown();
}

fn mime_of(path: &str) -> &'static str {
    match Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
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
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn main() {
    log::set_logger(&StderrLog).expect("logger");
    log::set_max_level(log::LevelFilter::Info);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(file) = args.first().filter(|a| !a.starts_with("--")).cloned() else {
        eprintln!(
            "usage: dlna_cast <file> [--srt f] [--live] [--seek secs] [--name text] [--local-ip a.b.c.d] [--controller [--audio id] [--sub id] [--ffmpeg path]]"
        );
        std::process::exit(2);
    };
    let live = args.iter().any(|a| a == "--live");
    let seek: Option<f64> = flag(&args, "--seek").map(|s| s.parse().expect("--seek seconds"));
    let name = flag(&args, "--name").map(|s| s.to_lowercase());
    let local: Ipv4Addr = flag(&args, "--local-ip")
        .unwrap_or_else(|| "192.168.50.218".into())
        .parse()
        .expect("--local-ip");
    let srt = flag(&args, "--srt").map(|p| SidecarSub {
        srt: std::fs::read(p).expect("srt file"),
    });

    println!("searching from {local} ...");
    let mut found = None;
    for d in ssdp::discover(&[local], Duration::from_secs(4)) {
        match description::fetch(&d.location, &d.server, Duration::from_secs(5)) {
            Ok(info) => {
                println!(
                    "- {} ({} {}) at {}",
                    info.friendly_name, info.manufacturer, info.model_name, d.location
                );
                if found.is_none()
                    && name
                        .as_ref()
                        .is_none_or(|n| info.friendly_name.to_lowercase().contains(n))
                {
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
    if args.iter().any(|a| a == "--controller") {
        return run_controller(&args, &file, info, seek);
    }
    let renderer = Renderer::new(info);
    let sink = renderer.protocol_info().expect("GetProtocolInfo");
    let profile = renderer.info().profile(&sink);
    println!(
        "using {}; sink has {} entries; containers {:?}",
        renderer.info().friendly_name,
        sink.split(',').count(),
        profile.containers
    );

    let bind_ip = local_ip_towards(disc.from).expect("local ip towards the TV");
    let server = CastServer::start(ServerConfig {
        bind_ip,
        allowed_peers: vec![disc.from],
    })
    .expect("server");
    let duration = duration_of(&file);
    let title = Path::new(&file)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Lanterna")
        .to_string();
    let mut item;
    if live {
        let d = duration.expect("--live needs ffprobe on PATH");
        let est_len = std::fs::metadata(&file).expect("file").len() + (d * 256_000.0 / 8.0) as u64;
        let url = server.set_live(
            Box::new(FfmpegTs { path: file.clone() }),
            "video/mpeg",
            est_len,
            d,
            srt,
        );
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
    // The seek and the end count from the cast, not from the encoder probe (seconds with a busy CPU).
    let casted = Instant::now();
    let mut seeked = seek.is_none();
    while casted.elapsed() < Duration::from_secs(20) {
        sleep(Duration::from_millis(100));
        if !seeked && casted.elapsed() >= Duration::from_secs(5) {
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
