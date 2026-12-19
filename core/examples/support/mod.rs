//! Helpers shared by the casting examples: stderr logger, ffmpeg live MPEG-TS source, ffprobe duration.

#![allow(dead_code)]

use std::io::Read;
use std::process::{Child, Command, Stdio};

use lanterna_core::cast::http::LiveSource;

pub struct StderrLog;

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
pub struct FfmpegTs {
    pub path: String,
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
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-ss",
                &format!("{start:.3}"),
                "-i",
                &self.path,
            ])
            .args([
                "-map",
                "0:v:0",
                "-map",
                "0:a:0?",
                "-copyts",
                "-muxdelay",
                "0",
                "-muxpreload",
                "0",
            ])
            .args([
                "-c:v", "copy", "-c:a", "aac", "-b:a", "256k", "-ac", "2", "-f", "mpegts", "pipe:1",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?;
        Ok(Box::new(ChildReader(child)))
    }
}

pub fn duration_of(path: &str) -> Option<f64> {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "csv=p=0",
            path,
        ])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}
