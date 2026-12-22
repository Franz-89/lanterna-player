//! The transport of Linux and macOS: HTTPS through `ureq` with `rustls`. Redirects are followed only
//! to `https` addresses (GitHub and Hugging Face send the files from their CDNs).

use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use super::{FetchError, STALL, Sink, Transport, fetch_verified_with};

/// Redirects followed before giving up.
const MAX_REDIRECTS: usize = 5;

/// Fetches an address with `ureq`.
pub struct UreqTransport {
    /// The version of Lanterna, for the `User-Agent`.
    pub version: String,
    /// No byte for this long: the connection is dead.
    pub stall: Duration,
}

impl UreqTransport {
    pub fn new(version: &str) -> Self {
        Self {
            version: version.to_string(),
            stall: STALL,
        }
    }
}

/// The address a redirect from `current` to `location` leads to; only `https` is allowed, whatever
/// the first address was.
pub(super) fn redirect_target(current: &str, location: &str) -> Result<String, String> {
    let absolute = if let Some(rest) = location.strip_prefix("//") {
        // Protocol-relative: another host, same scheme (only https passes below).
        format!("https://{rest}")
    } else if location.starts_with('/') {
        let scheme_end = current.find("://").map_or(0, |i| i + 3);
        let host_end = current[scheme_end..]
            .find('/')
            .map_or(current.len(), |i| scheme_end + i);
        format!("{}{location}", &current[..host_end])
    } else {
        location.to_string()
    };
    if absolute.starts_with("https://") {
        Ok(absolute)
    } else {
        Err("redirect to an address that is not https".into())
    }
}

impl Transport for UreqTransport {
    fn get(&self, url: &str, range_from: Option<u64>, sink: &mut dyn Sink) -> Result<(), String> {
        // `ring` has no post-quantum key exchange (rustls marks it deprecated for that); the
        // alternative, aws-lc, needs a C++ toolchain, and the hash of the file is checked anyway.
        #[allow(deprecated, reason = "ring is the provider that builds without CMake")]
        let provider = rustls::crypto::ring::default_provider();
        let tls = ureq::tls::TlsConfig::builder()
            .unversioned_rustls_crypto_provider(Arc::new(provider))
            .build();
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .user_agent(format!("Lanterna/{}", self.version))
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            // Each read of the transport, the body's included: a server that stops sending ends
            // this call by itself even when nobody is waiting for it any more. A slow download that
            // keeps delivering data is never cut, whatever its total time.
            .timeout_per_read(Some(self.stall))
            .build()
            .into();
        let mut current = url.to_string();
        for _ in 0..=MAX_REDIRECTS {
            let mut request = agent.get(&current);
            if let Some(offset) = range_from {
                request = request.header("Range", format!("bytes={offset}-"));
            }
            let mut response = request.call().map_err(|e| e.to_string())?;
            let status = response.status().as_u16();
            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                let location = response
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(|| format!("status {status} without a location"))?;
                current = redirect_target(&current, location)?;
                continue;
            }
            let header = |name: &str| {
                response
                    .headers()
                    .get(name)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string)
            };
            let content_range = header("content-range");
            let content_length = header("content-length").and_then(|v| v.trim().parse().ok());
            if !sink.answer(status, content_range.as_deref(), content_length) {
                return Ok(());
            }
            let mut body = response.body_mut().as_reader();
            let mut buffer = vec![0u8; 64 * 1024];
            loop {
                match body.read(&mut buffer) {
                    Ok(0) => return Ok(()),
                    Ok(n) => {
                        if !sink.data(&buffer[..n]) {
                            return Ok(());
                        }
                    }
                    Err(e) => return Err(format!("the response was cut short: {e}")),
                }
            }
        }
        Err("too many redirects".into())
    }
}

/// [`fetch_verified_with`] over [`UreqTransport`].
pub fn fetch_verified(
    url: &str,
    version: &str,
    dest: &Path,
    size: u64,
    sha256: &str,
    progress: &mut dyn FnMut(u64) -> bool,
) -> Result<(), FetchError> {
    let transport: Arc<dyn Transport> = Arc::new(UreqTransport::new(version));
    fetch_verified_with(&transport, url, dest, size, sha256, progress)
}
