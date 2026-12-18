//! The HTTP transport of the online translation: `https://` to any service and plain `http://` to
//! this computer, over `ureq` with the same TLS setup as the downloads. A request can be abandoned
//! at once: `ureq` blocks, so it runs on a helper thread and the caller waits on a channel that it
//! also uses to look at the stop flag.
//!
//! Redirects are never followed (they could carry the key and the text to another place), and a key
//! never goes in clear text to another computer. Neither the key nor a body ever reaches a log.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use lanterna_core::speech::http::{HttpResponse, is_loopback_host, parse_url, safe_url};
use lanterna_core::speech::{HttpTransport, SpeechError};

/// The largest answer that is read: a batch of ten lines is a few kilobytes.
const MAX_BODY: u64 = 8 * 1024 * 1024;

/// How often a waiting caller looks at the stop flag.
const POLL: Duration = Duration::from_millis(25);

/// What a request that was abandoned on purpose reports (the worker checks its flag first).
pub const CANCELLED: &str = "cancelled";

/// `ureq` behind the transport trait of the translation client.
#[derive(Clone, Default)]
pub struct UreqTransport {
    stop: Option<Arc<AtomicBool>>,
    agent: Arc<OnceLock<ureq::Agent>>,
    /// The agent for this computer's own services: never through a proxy.
    direct: Arc<OnceLock<ureq::Agent>>,
}

impl std::fmt::Debug for UreqTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UreqTransport")
            .field("cancellable", &self.stop.is_some())
            .finish()
    }
}

impl UreqTransport {
    /// A transport whose requests end within a fraction of a second after `stop` is set.
    pub fn cancellable(stop: Arc<AtomicBool>) -> UreqTransport {
        UreqTransport {
            stop: Some(stop),
            agent: Arc::default(),
            direct: Arc::default(),
        }
    }

    fn stopped(&self) -> bool {
        self.stop.as_ref().is_some_and(|s| s.load(Ordering::SeqCst))
    }

    /// The agent for `url`. A service on this computer gets the key over plain `http://`, so it is
    /// reached directly, never through a proxy from the environment.
    fn agent(&self, url: &str) -> ureq::Agent {
        let local = parse_url(url).is_some_and(|u| is_loopback_host(&u.host));
        if local {
            self.direct.get_or_init(|| build_agent(false)).clone()
        } else {
            self.agent.get_or_init(|| build_agent(true)).clone()
        }
    }
}

fn build_agent(env_proxy: bool) -> ureq::Agent {
    // `ring` has no post-quantum key exchange (rustls marks it deprecated for that); the
    // alternative, aws-lc, needs a C++ toolchain.
    #[allow(deprecated, reason = "ring is the provider that builds without CMake")]
    let provider = rustls::crypto::ring::default_provider();
    let tls = ureq::tls::TlsConfig::builder()
        .unversioned_rustls_crypto_provider(Arc::new(provider))
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .http_status_as_error(false)
        .user_agent(format!("Lanterna/{}", env!("CARGO_PKG_VERSION")))
        .timeout_connect(Some(Duration::from_secs(20)))
        .proxy(if env_proxy {
            ureq::Proxy::try_from_env()
        } else {
            None
        })
        .build()
        .into()
}

/// Whether a request may be sent at all: a usable URL, no line break in a header, and a key only
/// over `https://` or to this computer.
pub fn check_request(url: &str, headers: &[(String, String)]) -> Result<(), SpeechError> {
    let parsed = parse_url(url)
        .ok_or_else(|| SpeechError::Unsupported(format!("not a usable URL: {}", safe_url(url))))?;
    let local = is_loopback_host(&parsed.host);
    if !parsed.https && !local {
        // A service on the local network may speak plain http, but only without a key.
        if headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("authorization"))
        {
            return Err(SpeechError::Unsupported(
                "a key is not sent over plain http to another computer".into(),
            ));
        }
    }
    for (name, value) in headers {
        if name.contains(['\r', '\n', ':']) || value.contains(['\r', '\n']) {
            return Err(SpeechError::Unsupported(
                "a header contains a line break".into(),
            ));
        }
    }
    Ok(())
}

fn map_error(e: &ureq::Error) -> SpeechError {
    match e {
        ureq::Error::Timeout(_) => SpeechError::Timeout,
        // The text of the error names the address at most, never the key or a body.
        other => SpeechError::Http(other.to_string()),
    }
}

/// The blocking exchange.
fn send(
    agent: &ureq::Agent,
    url: &str,
    headers: &[(String, String)],
    body: &[u8],
    timeout: Duration,
) -> Result<HttpResponse, SpeechError> {
    let mut request = agent
        .post(url)
        .config()
        .timeout_global(Some(timeout))
        .build()
        .content_type("application/json");
    for (name, value) in headers {
        request = request.header(name.as_str(), value.as_str());
    }
    let mut response = request.send(body).map_err(|e| map_error(&e))?;
    let status = response.status().as_u16();
    let headers = response
        .headers()
        .iter()
        .filter_map(|(name, value)| {
            Some((
                name.as_str().to_ascii_lowercase(),
                value.to_str().ok()?.to_string(),
            ))
        })
        .collect();
    let body = response
        .body_mut()
        .with_config()
        .limit(MAX_BODY)
        .read_to_vec()
        .map_err(|e| map_error(&e))?;
    Ok(HttpResponse {
        status,
        headers,
        body,
    })
}

impl HttpTransport for UreqTransport {
    fn post_json(
        &self,
        url: &str,
        headers: &[(String, String)],
        body: &[u8],
        timeout: Duration,
    ) -> Result<HttpResponse, SpeechError> {
        check_request(url, headers)?;
        if self.stopped() {
            return Err(SpeechError::Io(CANCELLED.into()));
        }
        let (tx, rx) = channel();
        let stop = self.stop.clone();
        let (agent, url, headers, body) = (
            self.agent(url),
            url.to_string(),
            headers.to_vec(),
            body.to_vec(),
        );
        // Detached on purpose: when the caller gives up, the thread ends with its own timeout.
        std::thread::Builder::new()
            .name("lanterna-translate-http".into())
            .spawn(move || {
                // The caller may have given up while this thread was starting: send nothing then.
                if stop.is_some_and(|s| s.load(Ordering::SeqCst)) {
                    return;
                }
                let _ = tx.send(send(&agent, &url, &headers, &body, timeout));
            })
            .map_err(|e| SpeechError::Io(format!("cannot start the request: {e}")))?;
        loop {
            match rx.recv_timeout(POLL) {
                Ok(answer) if self.stopped() => {
                    drop(answer);
                    return Err(SpeechError::Io(CANCELLED.into()));
                }
                Ok(answer) => return answer,
                Err(RecvTimeoutError::Timeout) if self.stopped() => {
                    return Err(SpeechError::Io(CANCELLED.into()));
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(SpeechError::Io("the request thread ended".into()));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::time::Instant;

    fn auth() -> Vec<(String, String)> {
        vec![("Authorization".into(), "Bearer sk-test".into())]
    }

    #[test]
    fn https_goes_anywhere_and_plain_http_only_to_this_computer_with_a_key() {
        assert!(check_request("https://api.openai.com/v1/chat/completions", &auth()).is_ok());
        assert!(check_request("http://127.0.0.1:11434/v1/chat/completions", &auth()).is_ok());
        assert!(check_request("http://localhost:1234/v1/chat/completions", &auth()).is_ok());
        assert!(check_request("http://192.168.1.5:8080/v1/chat/completions", &[]).is_ok());
        let refused = check_request("http://192.168.1.5:8080/v1/chat/completions", &auth());
        assert!(matches!(refused, Err(SpeechError::Unsupported(_))));
        assert!(matches!(
            check_request("nonsense", &[]),
            Err(SpeechError::Unsupported(_))
        ));
    }

    #[test]
    fn a_header_cannot_carry_a_line_break() {
        let bad = vec![("X-Test".to_string(), "a\r\nInjected: 1".to_string())];
        assert!(check_request("https://example.com/v1", &bad).is_err());
        let bad_name = vec![("X:Test".to_string(), "a".to_string())];
        assert!(check_request("https://example.com/v1", &bad_name).is_err());
    }

    #[test]
    fn the_key_is_not_in_the_text_of_an_error_or_of_the_transport() {
        let transport = UreqTransport::default();
        assert!(!format!("{transport:?}").contains("sk-"));
        let err = check_request("http://10.0.0.2/v1", &auth()).unwrap_err();
        assert!(!err.to_string().contains("sk-test"));
    }

    /// A server that answers one request with `answer` after reading the request.
    fn serve(answer: &'static str) -> (u16, std::thread::JoinHandle<Vec<u8>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut seen = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = stream.read(&mut buf).unwrap();
                seen.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&seen).to_string();
                if let Some(at) = text.find("\r\n\r\n") {
                    let length = text
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length: ")?
                                .trim()
                                .parse::<usize>()
                                .ok()
                        })
                        .unwrap_or(0);
                    if seen.len() >= at + 4 + length {
                        break;
                    }
                }
            }
            stream.write_all(answer.as_bytes()).unwrap();
            seen
        });
        (port, handle)
    }

    #[test]
    fn a_post_to_this_computer_returns_the_status_and_the_body() {
        let (port, server) = serve(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}",
        );
        let transport = UreqTransport::default();
        let answer = transport
            .post_json(
                &format!("http://127.0.0.1:{port}/v1/chat/completions"),
                &auth(),
                b"{\"a\":1}",
                Duration::from_secs(5),
            )
            .unwrap();
        assert_eq!(answer.status, 200);
        assert_eq!(answer.body, b"{\"ok\":true}");
        let request = String::from_utf8_lossy(&server.join().unwrap()).to_string();
        assert!(
            request.starts_with("POST /v1/chat/completions HTTP/1.1"),
            "{request}"
        );
        assert!(
            request
                .to_ascii_lowercase()
                .contains("authorization: bearer sk-test")
        );
        assert!(
            request
                .to_ascii_lowercase()
                .contains("content-type: application/json")
        );
        assert!(request.ends_with("{\"a\":1}"));
    }

    #[test]
    fn an_error_status_is_an_answer_not_a_failure_and_a_redirect_is_not_followed() {
        let (port, server) =
            serve("HTTP/1.1 401 Unauthorized\r\nContent-Length: 2\r\nConnection: close\r\n\r\nno");
        let answer = UreqTransport::default()
            .post_json(
                &format!("http://127.0.0.1:{port}/v1"),
                &[],
                b"{}",
                Duration::from_secs(5),
            )
            .unwrap();
        server.join().unwrap();
        assert_eq!((answer.status, answer.body.as_slice()), (401, &b"no"[..]));
        let (port, server) = serve(
            "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/elsewhere\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
        let answer = UreqTransport::default()
            .post_json(
                &format!("http://127.0.0.1:{port}/v1"),
                &[],
                b"{}",
                Duration::from_secs(5),
            )
            .unwrap();
        server.join().unwrap();
        assert_eq!(answer.status, 302);
    }

    #[test]
    fn a_request_to_a_server_that_never_answers_ends_at_once_when_stopped() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let hold = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            std::thread::sleep(Duration::from_secs(4));
            drop(stream);
        });
        let stop = Arc::new(AtomicBool::new(false));
        let transport = UreqTransport::cancellable(Arc::clone(&stop));
        let flag = Arc::clone(&stop);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            flag.store(true, Ordering::SeqCst);
        });
        let began = Instant::now();
        let answer = transport.post_json(
            &format!("http://127.0.0.1:{port}/v1"),
            &[],
            b"{}",
            Duration::from_secs(30),
        );
        assert!(
            matches!(&answer, Err(SpeechError::Io(why)) if why == CANCELLED),
            "{answer:?}"
        );
        assert!(
            began.elapsed() < Duration::from_secs(2),
            "{:?}",
            began.elapsed()
        );
        // Already stopped: nothing is sent.
        assert!(matches!(
            transport.post_json("http://127.0.0.1:9/v1", &[], b"{}", Duration::from_secs(1)),
            Err(SpeechError::Io(_))
        ));
        hold.join().unwrap();
    }

    #[test]
    fn a_server_that_is_too_slow_is_a_timeout() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let hold = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            std::thread::sleep(Duration::from_secs(2));
            drop(stream);
        });
        let answer = UreqTransport::default().post_json(
            &format!("http://127.0.0.1:{port}/v1"),
            &[],
            b"{}",
            Duration::from_millis(300),
        );
        assert!(matches!(answer, Err(SpeechError::Timeout)), "{answer:?}");
        hold.join().unwrap();
    }
}
