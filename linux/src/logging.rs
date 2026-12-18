//! A small stderr logger for the `log` macros the core and the cast code use. The level comes from
//! `LANTERNA_LOG` (`error`, `warn`, `info`, `debug` or `trace`); without it only warnings and
//! errors are shown, as before.

use log::{Level, LevelFilter, Log, Metadata, Record};

struct StderrLogger(LevelFilter);

impl Log for StderrLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= self.0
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
            crate::timing::now_ms(),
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
mod tests {
    use super::*;

    #[test]
    fn the_level_comes_from_the_variable_and_defaults_to_warnings() {
        assert_eq!(level_of(None), LevelFilter::Warn);
        assert_eq!(level_of(Some("info")), LevelFilter::Info);
        assert_eq!(level_of(Some(" DEBUG ")), LevelFilter::Debug);
        assert_eq!(level_of(Some("nonsense")), LevelFilter::Warn);
    }
}
