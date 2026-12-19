//! Manual test tool: serves one file to a TV with the casting HTTP server and prints the URL to load.
//!
//! `cargo run -p lanterna-core --example cast_serve -- <tv-ip> <file> <mime> [--srt <file.srt>] [--live]`
//!
//! With `--live` the file goes out as a live MPEG-TS stream (video copied, audio to AAC) made by the
//! `ffmpeg` found on PATH, with an estimated length so the TV can seek by bytes. Type a time in seconds
//! and Enter to send a seek hint; an empty line or EOF stops the server.

use std::io::BufRead;
use std::net::IpAddr;

use lanterna_core::cast::http::{CastServer, ServerConfig, SidecarSub, local_ip_towards};

mod support;
use support::{FfmpegTs, StderrLog, duration_of};

fn main() {
    log::set_logger(&StderrLog).expect("logger");
    log::set_max_level(log::LevelFilter::Info);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [tv, file, mime, rest @ ..] = args.as_slice() else {
        eprintln!("usage: cast_serve <tv-ip> <file> <mime> [--srt <file.srt>] [--live]");
        std::process::exit(2);
    };
    let tv: IpAddr = tv.parse().expect("tv ip");
    let srt = rest.iter().position(|a| a == "--srt").map(|i| SidecarSub {
        srt: std::fs::read(&rest[i + 1]).expect("srt file"),
    });
    let live = rest.iter().any(|a| a == "--live");

    let bind_ip = local_ip_towards(tv).expect("local ip");
    let server = CastServer::start(ServerConfig {
        bind_ip,
        allowed_peers: vec![tv],
    })
    .expect("server");
    let url = if live {
        let duration = duration_of(file).expect("ffprobe on PATH");
        let est_len =
            std::fs::metadata(file).expect("file").len() + (duration * 256_000.0 / 8.0) as u64;
        server.set_live(
            Box::new(FfmpegTs { path: file.clone() }),
            "video/mpeg",
            est_len,
            duration,
            srt,
        )
    } else {
        server.set_file(file, mime, srt)
    };
    println!("URL {url}");
    if let Some(sub) = server.subtitle_url() {
        println!("SUB {sub}");
    }
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        match line.trim().parse::<f64>() {
            Ok(t) => server.seek_hint(t),
            Err(_) => break,
        }
    }
    server.stop();
}
