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

#[test]
fn a_second_call_does_not_panic() {
    init_logging();
    init_logging();
}
