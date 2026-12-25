//! A small stderr logger for the `log` macros the core and the bridge use, as the Linux app has. The
//! level comes from `LANTERNA_LOG` (`error`, `warn`, `info`, `debug` or `trace`); without it only
//! warnings and errors are shown.

use std::sync::OnceLock;
use std::time::Instant;

use log::{Level, LevelFilter, Log, Metadata, Record};

struct StderrLogger(LevelFilter);

/// When the logger was installed: the time stamp of a line counts from here.
static START: OnceLock<Instant> = OnceLock::new();

/// The HTTP and TLS crates log requests at debug and trace level, headers included (the API key of
/// an online translation service): those lines are never written.
fn is_wire_log(target: &str) -> bool {
    ["ureq", "ureq_proto", "rustls"]
        .iter()
        .any(|c| target == *c || target.starts_with(&format!("{c}::")))
}

impl Log for StderrLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= self.0
            && (metadata.level() <= Level::Info || !is_wire_log(metadata.target()))
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let tag = match record.level() {
            Level::Error => "ERROR",
            Level::Warn => "WARN ",
            Level::Info => "INFO ",
            Level::Debug => "DEBUG",
            Level::Trace => "TRACE",
        };
        let ms = START.get().map_or(0, |s| s.elapsed().as_millis());
        eprintln!("[{ms:>6} ms] {tag} {}: {}", record.target(), record.args());
    }

    fn flush(&self) {}
}

/// The level a `LANTERNA_LOG` value asks for; anything unknown keeps the default (warnings).
fn level_of(value: Option<&str>) -> LevelFilter {
    value
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(LevelFilter::Warn)
}

/// Writing to a program that has ended then fails instead of ending the app: the core is a library in a Swift program,
/// where SIGPIPE is not ignored as it is in a Rust one. The programs the core starts get the default back.
fn ignore_broken_pipes() {
    #[cfg(unix)]
    // SAFETY: ignoring a signal installs no handler.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_IGN);
    }
}

/// Readies the library: broken pipes are ignored and the logger that writes to stderr is installed. Call once at start,
/// before the player is created; a later call changes nothing.
#[uniffi::export]
pub fn init_logging() {
    ignore_broken_pipes();
    let level = level_of(std::env::var("LANTERNA_LOG").ok().as_deref());
    START.get_or_init(Instant::now);
    if log::set_boxed_logger(Box::new(StderrLogger(level))).is_ok() {
        log::set_max_level(level);
    }
}

#[cfg(test)]
mod tests;
