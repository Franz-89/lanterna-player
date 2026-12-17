//! Manual test tool: serves one file to a TV with the casting HTTP server and prints the URL to load.
//!
//! `cargo run -p lanterna-core --example cast_serve -- <tv-ip> <file> <mime> [--srt <file.srt>] [--live]`
//!
//! With `--live` the file goes out as a live MPEG-TS stream (video copied, audio to AAC) made by the
//! `ffmpeg` found on PATH, with an estimated length so the TV can seek by bytes. Type a time in seconds
//! and Enter to send a seek hint; an empty line or EOF stops the server.

use std::io::{BufRead, Read};
use std::net::IpAddr;
use std::process::{Child, Command, Stdio};

use lanterna_core::cast::http::{CastServer, LiveSource, ServerConfig, SidecarSub, local_ip_towards};

struct StderrLog;

impl log::Log for StderrLog {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }
    fn log(&self, r: &log::Record) {
        if r.level() <= log::Level::Info {
            eprintln!("{} {}", r.level(), r.args());
        }
    }
    fn flush(&self) {}
}

/// Live MPEG-TS from ffmpeg: video copied (Annex B), first audio track to stereo AAC.
struct FfmpegTs {
    path: String,
}

/// Kills ffmpeg when the server drops the reader (client gone or seek).
struct ChildReader(Child);

impl Read for ChildReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.stdout.as_mut().expect("piped stdout").read(buf)
    }
}

impl Drop for ChildReader {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl LiveSource for FfmpegTs {
    fn open(&self, start: f64) -> std::io::Result<Box<dyn Read + Send>> {
        eprintln!("ffmpeg from {start:.2}s");
        let child = Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-ss", &format!("{start:.3}"), "-i", &self.path])
            .args(["-map", "0:v:0", "-map", "0:a:0?", "-copyts", "-muxdelay", "0", "-muxpreload", "0"])
            .args(["-c:v", "copy", "-c:a", "aac", "-b:a", "256k", "-ac", "2", "-f", "mpegts", "pipe:1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?;
        Ok(Box::new(ChildReader(child)))
    }
}

fn duration_of(path: &str) -> f64 {
    let out = Command::new("ffprobe")
        .args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", path])
        .output()
        .expect("ffprobe on PATH");
    String::from_utf8_lossy(&out.stdout).trim().parse().expect("duration")
}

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
    let server = CastServer::start(ServerConfig { bind_ip, allowed_peers: vec![tv] }).expect("server");
    let url = if live {
        let duration = duration_of(file);
        let est_len = std::fs::metadata(file).expect("file").len() + (duration * 256_000.0 / 8.0) as u64;
        server.set_live(Box::new(FfmpegTs { path: file.clone() }), "video/mpeg", est_len, duration, srt)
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
