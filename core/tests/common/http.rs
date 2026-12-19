//! Helpers for the tests that talk raw HTTP to the casting server.

/// Splits `http://host:port/path` into `host:port` and `/path`.
pub fn host_port(url: &str) -> (String, String) {
    let rest = url.strip_prefix("http://").unwrap();
    let (hp, path) = rest.split_once('/').unwrap();
    (hp.to_string(), format!("/{path}"))
}
