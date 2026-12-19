//! A small stderr logger for the `log` macros the core and the cast code use. The level comes from
//! `LANTERNA_LOG` (`error`, `warn`, `info`, `debug` or `trace`); without it only warnings and
//! errors are shown, as before.

use log::{Level, LevelFilter, Log, Metadata, Record};

struct StderrLogger(LevelFilter);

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
        eprintln!(
            "[{:>6} ms] {tag} {}: {}",
            crate::platform::timing::now_ms(),
            record.target(),
            record.args()
        );
    }

    fn flush(&self) {}
}

/// The level a `LANTERNA_LOG` value asks for; anything unknown keeps the default (warnings).
fn level_of(value: Option<&str>) -> LevelFilter {
    value
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(LevelFilter::Warn)
}

/// Installs the logger once; later calls are ignored.
pub fn init() {
    let level = level_of(std::env::var("LANTERNA_LOG").ok().as_deref());
    if log::set_boxed_logger(Box::new(StderrLogger(level))).is_ok() {
        log::set_max_level(level);
    }
}

#[cfg(test)]
mod tests;
