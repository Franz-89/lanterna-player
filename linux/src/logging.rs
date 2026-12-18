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
    fn http_and_tls_wire_logs_are_never_written() {
        let logger = StderrLogger(LevelFilter::Trace);
        let meta = |level, target| Metadata::builder().level(level).target(target).build();
        assert!(!logger.enabled(&meta(Level::Trace, "ureq::unversioned::transport")));
        assert!(!logger.enabled(&meta(Level::Debug, "ureq_proto::client")));
        assert!(!logger.enabled(&meta(Level::Debug, "rustls")));
        assert!(logger.enabled(&meta(Level::Warn, "ureq")));
        assert!(logger.enabled(&meta(Level::Trace, "lanterna::speech")));
        assert!(logger.enabled(&meta(Level::Trace, "ureqx")));
    }

    #[test]
    fn the_level_comes_from_the_variable_and_defaults_to_warnings() {
        assert_eq!(level_of(None), LevelFilter::Warn);
        assert_eq!(level_of(Some("info")), LevelFilter::Info);
        assert_eq!(level_of(Some(" DEBUG ")), LevelFilter::Debug);
        assert_eq!(level_of(Some("nonsense")), LevelFilter::Warn);
    }
}
