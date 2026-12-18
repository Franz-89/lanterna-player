//! What the shared core no longer keeps: the online translation settings and the way a chat client
//! carries an API key. The Mac app still has the online dialog; until it gets the local-only
//! translation UI, the choices live here for the session only (they are not saved to disk).

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use lanterna_core::speech::HttpTransport;
use lanterna_core::speech::SpeechError;
use lanterna_core::speech::http::HttpResponse;

/// Where subtitles are translated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TranslationEngine {
    #[default]
    Local,
    Online,
}

/// The online translation choices of the session.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OnlineSettings {
    pub engine: TranslationEngine,
    pub service: Option<String>,
    pub address: Option<String>,
    pub model: Option<String>,
    /// Services the user accepted to send the text to.
    pub notice: Vec<String>,
}

static ONLINE: Mutex<OnlineSettings> = Mutex::new(OnlineSettings {
    engine: TranslationEngine::Local,
    service: None,
    address: None,
    model: None,
    notice: Vec::new(),
});

fn lock() -> MutexGuard<'static, OnlineSettings> {
    ONLINE.lock().unwrap_or_else(|p| p.into_inner())
}

/// The online choices of this session.
pub fn online() -> OnlineSettings {
    lock().clone()
}

/// Replaces the online choices of this session.
pub fn set_online(settings: OnlineSettings) {
    *lock() = settings;
}

/// Changes the online choices of this session in place.
pub fn update_online(change: impl FnOnce(&mut OnlineSettings)) {
    change(&mut lock());
}

/// A transport that adds the API key as a bearer token and, for a cloud service, leaves out the token
/// limit and the temperature (cloud models differ in what they accept). The core client only knows the
/// local server.
pub struct KeyedTransport {
    pub inner: Arc<dyn HttpTransport>,
    pub key: Option<String>,
    pub tuned: bool,
}

impl HttpTransport for KeyedTransport {
    fn post_json(
        &self,
        url: &str,
        headers: &[(String, String)],
        body: &[u8],
        timeout: Duration,
    ) -> Result<HttpResponse, SpeechError> {
        let mut headers = headers.to_vec();
        if let Some(key) = self.key.as_deref().filter(|k| !k.is_empty()) {
            headers.push(("Authorization".to_string(), format!("Bearer {key}")));
        }
        // `/v1beta/openai` (Gemini) already names the API version.
        let url = url.replace("/openai/v1/chat/completions", "/openai/chat/completions");
        let body = if self.tuned {
            body.to_vec()
        } else {
            match serde_json::from_slice::<serde_json::Value>(body) {
                Ok(mut json) => {
                    if let Some(map) = json.as_object_mut() {
                        map.remove("max_tokens");
                        map.remove("temperature");
                    }
                    json.to_string().into_bytes()
                }
                Err(_) => body.to_vec(),
            }
        };
        self.inner.post_json(&url, &headers, &body, timeout)
    }
}
