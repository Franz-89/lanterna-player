//! Subtitle translation through an OpenAI-compatible chat server (`llama-server`, Ollama, LM Studio,
//! or a cloud endpoint with the user's key). The transport is a trait: core only has the plain-HTTP
//! one for this PC; the app plugs in WinHTTP for `https://`.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use super::SpeechError;
use super::http::{HttpResponse, http_post_json, is_loopback_host, parse_url};
use super::srt::Cue;

/// Lines translated per request.
pub const BATCH_LINES: usize = 10;
/// Earlier lines shown to the model as context.
pub const CONTEXT_LINES: usize = 2;

/// Sends a JSON POST to a full URL.
pub trait HttpTransport: Send + Sync {
    fn post_json(&self, url: &str, headers: &[(String, String)], body: &[u8], timeout: Duration) -> Result<HttpResponse, SpeechError>;
}

/// Plain HTTP to this PC (`127.0.0.1`, `localhost`, `[::1]`); refuses everything else.
#[derive(Debug, Clone, Copy, Default)]
pub struct LocalHttp;

impl HttpTransport for LocalHttp {
    fn post_json(&self, url: &str, headers: &[(String, String)], body: &[u8], timeout: Duration) -> Result<HttpResponse, SpeechError> {
        let parsed = parse_url(url).ok_or_else(|| SpeechError::Unsupported(format!("not a usable URL: {url}")))?;
        if parsed.https || !is_loopback_host(&parsed.host) {
            return Err(SpeechError::Unsupported("the built-in transport only speaks plain HTTP to this PC".into()));
        }
        let headers: Vec<(&str, &str)> = headers.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        http_post_json(parsed.port, &parsed.path, &headers, body, timeout)
    }
}

/// `<base>/v1/chat/completions`; a base that already ends in `/v1` is not doubled.
pub fn chat_url(base: &str) -> String {
    let base = base.trim().trim_end_matches('/');
    // `/v1` (OpenAI, Anthropic, Ollama, LM Studio) and `/v1beta/openai` (Gemini) already name the API version.
    if base.ends_with("/v1") || base.ends_with("/openai") { format!("{base}/chat/completions") } else { format!("{base}/v1/chat/completions") }
}

fn flatten(text: &str) -> String {
    text.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" / ")
}

/// The user message for one batch. Everything is in one message because Gemma has no system role.
/// Line breaks inside a cue travel as ` / `.
pub fn build_prompt(context: &[String], lines: &[String], target_name: &str) -> String {
    let mut p = format!(
        "Translate these numbered subtitle lines into {target_name}.\n\
         Rules:\n\
         - Reply with exactly {} lines, numbered like the input (\"1. text\"), same numbers, same order.\n\
         - Translate only. No explanations, no notes, no quotation marks added.\n\
         - Keep the \" / \" separators inside a line where they are.\n\
         - Lines under \"Context\" are earlier lines, only to help you understand. Do not translate or repeat them.\n",
        lines.len()
    );
    if !context.is_empty() {
        p.push_str("\nContext (do not translate):\n");
        for c in context {
            p.push_str(&format!("> {}\n", flatten(c)));
        }
    }
    p.push_str("\nLines to translate:\n");
    for (i, l) in lines.iter().enumerate() {
        p.push_str(&format!("{}. {}\n", i + 1, flatten(l)));
    }
    p
}

fn numbered(line: &str) -> Option<(usize, &str)> {
    let line = line.trim_start();
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || digits > 4 {
        return None;
    }
    let rest = line[digits..].strip_prefix(['.', ')', ':'])?;
    Some((line[..digits].parse().ok()?, rest.trim()))
}

/// Maps the model's answer back to `expected` lines, restoring ` / ` as line breaks. Any mismatch
/// in numbering, count or emptiness gives [`SpeechError::BadBatch`]: the caller then translates the
/// lines one at a time. For a single line an unnumbered answer is accepted.
pub fn parse_batch(answer: &str, expected: usize) -> Result<Vec<String>, SpeechError> {
    let bad = |why: String| Err(SpeechError::BadBatch(why));
    let mut out: Vec<String> = Vec::new();
    let mut plain: Vec<&str> = Vec::new();
    for line in answer.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("```")) {
        match numbered(line) {
            Some((n, text)) if n == out.len() + 1 => out.push(text.to_string()),
            Some((n, _)) => return bad(format!("expected line {}, got {n}", out.len() + 1)),
            None if out.is_empty() => plain.push(line),
            None => {
                let last = out.last_mut().expect("not empty");
                last.push_str(" / ");
                last.push_str(line);
            }
        }
    }
    if out.is_empty() && expected == 1 && !plain.is_empty() {
        out.push(plain.join(" / "));
    }
    if out.len() != expected {
        return bad(format!("expected {expected} lines, got {}", out.len()));
    }
    if out.iter().any(|l| l.is_empty()) {
        return bad("an empty line".into());
    }
    Ok(out.into_iter().map(|l| l.replace(" / ", "\n")).collect())
}

/// The request body of one chat completion.
pub fn chat_body(model: &str, prompt: &str, max_tokens: u32) -> Vec<u8> {
    chat_body_with(model, prompt, Some(max_tokens), Some(0.1))
}

/// Like [`chat_body`], leaving out the limit and the temperature when `None`: cloud models differ in
/// what they accept (`max_tokens` against `max_completion_tokens`, a fixed temperature), and every
/// one of them has sensible defaults.
pub fn chat_body_with(model: &str, prompt: &str, max_tokens: Option<u32>, temperature: Option<f64>) -> Vec<u8> {
    let mut body = json!({"model": model, "messages": [{"role": "user", "content": prompt}], "stream": false});
    if let Some(t) = temperature {
        body["temperature"] = json!(t);
    }
    if let Some(m) = max_tokens {
        body["max_tokens"] = json!(m);
    }
    body.to_string().into_bytes()
}

/// `choices[0].message.content` of a chat completion answer.
pub fn parse_chat_content(body: &[u8]) -> Result<String, SpeechError> {
    let json: Value = serde_json::from_slice(body).map_err(|e| SpeechError::Parse(e.to_string()))?;
    json.pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| SpeechError::Parse("no message in the answer".into()))
}

fn max_tokens_for(lines: &[String]) -> u32 {
    let chars: usize = lines.iter().map(|l| l.chars().count()).sum();
    (chars + 32 * lines.len()).clamp(256, 4096) as u32
}

/// A chat server to translate with.
#[derive(Clone)]
pub struct ChatClient {
    pub transport: Arc<dyn HttpTransport>,
    /// For example `http://127.0.0.1:8081` or `https://api.openai.com/v1`.
    pub base_url: String,
    /// Sent as `Authorization: Bearer`; `None` for a local server.
    pub api_key: Option<String>,
    pub model: String,
    pub timeout: Duration,
    /// Send `max_tokens` and a low temperature (right for a local server); a cloud service gets neither.
    pub tuned: bool,
}

impl ChatClient {
    pub fn new(transport: Arc<dyn HttpTransport>, base_url: &str, model: &str) -> Self {
        Self { transport, base_url: base_url.to_string(), api_key: None, model: model.to_string(), timeout: Duration::from_secs(120), tuned: true }
    }

    /// One user message in, the answer text out.
    pub fn complete(&self, prompt: &str, max_tokens: u32) -> Result<String, SpeechError> {
        let mut headers = Vec::new();
        if let Some(key) = self.api_key.as_deref().filter(|k| !k.is_empty()) {
            headers.push(("Authorization".to_string(), format!("Bearer {key}")));
        }
        let body = if self.tuned { chat_body(&self.model, prompt, max_tokens) } else { chat_body_with(&self.model, prompt, None, None) };
        let response = self.transport.post_json(&chat_url(&self.base_url), &headers, &body, self.timeout)?.error_for_status()?;
        parse_chat_content(&response.body)
    }

    /// Translates a batch (up to [`BATCH_LINES`]) with the given context lines. `BadBatch` means
    /// the answer did not match; see [`parse_batch`].
    pub fn translate_batch(&self, context: &[String], lines: &[String], target_name: &str) -> Result<Vec<String>, SpeechError> {
        let answer = self.complete(&build_prompt(context, lines, target_name), max_tokens_for(lines))?;
        parse_batch(&answer, lines.len())
    }

    /// Translates the cues keeping their timings, in batches of [`BATCH_LINES`] with the two
    /// previous original lines as context. A batch that does not map back is redone one line at a
    /// time; a single line that still does not is kept as it was. Transport errors stop it.
    /// `progress` gets the number of cues done so far.
    pub fn translate_cues(&self, cues: &[Cue], target_name: &str, progress: impl FnMut(usize)) -> Result<Vec<Cue>, SpeechError> {
        self.translate_cues_after(&[], cues, target_name, progress)
    }

    /// Like [`Self::translate_cues`], with the lines that came `before` (already translated elsewhere)
    /// as context for the first batch. Only `cues` are translated and returned.
    pub fn translate_cues_after(&self, before: &[Cue], cues: &[Cue], target_name: &str, progress: impl FnMut(usize)) -> Result<Vec<Cue>, SpeechError> {
        Ok(self.translate_cues_detailed(before, cues, target_name, progress)?.into_iter().map(|t| t.cue).collect())
    }

    /// Like [`Self::translate_cues_after`], saying for each line whether it was translated: a line that the
    /// model could not give back even on its own keeps its text and has `done == false`, so that the caller
    /// can try it again later instead of counting it as finished.
    pub fn translate_cues_detailed(&self, before: &[Cue], cues: &[Cue], target_name: &str, mut progress: impl FnMut(usize)) -> Result<Vec<Translated>, SpeechError> {
        let mut out: Vec<Translated> = Vec::with_capacity(cues.len());
        let offset = before.len();
        let all: Vec<&Cue> = before.iter().chain(cues).collect();
        for (b, batch) in cues.chunks(BATCH_LINES).enumerate() {
            let first = b * BATCH_LINES;
            let context_of = |at: usize| -> Vec<String> {
                let at = at + offset;
                all[at.saturating_sub(CONTEXT_LINES)..at].iter().map(|c| c.text.clone()).collect()
            };
            let lines: Vec<String> = batch.iter().map(|c| c.text.clone()).collect();
            let texts: Vec<(String, bool)> = match self.translate_batch(&context_of(first), &lines, target_name) {
                Ok(texts) => texts.into_iter().map(|t| (t, true)).collect(),
                Err(SpeechError::BadBatch(why)) => {
                    log::warn!("translation batch at cue {first} did not match ({why}); going line by line");
                    let mut texts = Vec::with_capacity(lines.len());
                    for (i, line) in lines.iter().enumerate() {
                        let one = self.translate_batch(&context_of(first + i), std::slice::from_ref(line), target_name);
                        texts.push(match one {
                            Ok(mut t) => (t.remove(0), true),
                            Err(SpeechError::BadBatch(_)) => (line.clone(), false),
                            Err(e) => return Err(e),
                        });
                    }
                    texts
                }
                Err(e) => return Err(e),
            };
            out.extend(batch.iter().zip(texts).map(|(c, (text, done))| Translated { cue: Cue { start: c.start, end: c.end, text }, done }));
            progress(out.len());
        }
        Ok(out)
    }
}

/// A cue after translation.
#[derive(Debug, Clone, PartialEq)]
pub struct Translated {
    pub cue: Cue,
    /// The text is the translation; `false` when it is still the original.
    pub done: bool,
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::speech::http::test_server::{ok_json, serve_once};

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn urls() {
        assert_eq!(chat_url("http://127.0.0.1:8081"), "http://127.0.0.1:8081/v1/chat/completions");
        assert_eq!(chat_url("https://api.openai.com/v1/"), "https://api.openai.com/v1/chat/completions");
        assert_eq!(chat_url("https://generativelanguage.googleapis.com/v1beta/openai"), "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions");
    }

    #[test]
    fn prompt_has_rules_context_and_numbered_lines() {
        let p = build_prompt(&s(&["Before one", "Before\ntwo"]), &s(&["Hello", "Two\nlines"]), "Italian");
        assert!(p.starts_with("Translate these numbered subtitle lines into Italian."));
        assert!(p.contains("exactly 2 lines"));
        assert!(p.contains("Context (do not translate):\n> Before one\n> Before / two\n"));
        assert!(p.ends_with("Lines to translate:\n1. Hello\n2. Two / lines\n"));
        assert!(!build_prompt(&[], &s(&["x"]), "French").contains("Context (do not translate)"));
    }

    #[test]
    fn parses_a_good_answer_and_restores_line_breaks() {
        let got = parse_batch("1. Ciao\n2. Due / righe\n3) Tre", 3).unwrap();
        assert_eq!(got, ["Ciao", "Due\nrighe", "Tre"]);
    }

    #[test]
    fn tolerates_preamble_fences_blank_lines_and_wrapped_lines() {
        let got = parse_batch("Here you go:\n```\n1. Uno\n\n2: Due\ncontinua\n```", 2).unwrap();
        assert_eq!(got, ["Uno", "Due\ncontinua"]);
    }

    #[test]
    fn a_single_line_may_come_back_unnumbered() {
        assert_eq!(parse_batch("Ciao a tutti", 1).unwrap(), ["Ciao a tutti"]);
        assert!(matches!(parse_batch("Ciao a tutti", 2), Err(SpeechError::BadBatch(_))));
    }

    #[test]
    fn broken_answers_are_bad_batches() {
        for (answer, n) in [("1. a\n2. b", 3), ("1. a\n2. b\n3. c", 2), ("1. a\n3. c", 2), ("2. a\n1. b", 2), ("1. a\n2.", 2), ("", 1), ("nothing numbered", 2)] {
            assert!(matches!(parse_batch(answer, n), Err(SpeechError::BadBatch(_))), "{answer:?}");
        }
    }

    #[test]
    fn body_and_content() {
        let body: Value = serde_json::from_slice(&chat_body("gemma", "hi", 300)).unwrap();
        assert_eq!(body["model"], "gemma");
        assert_eq!(body["messages"][0], json!({"role": "user", "content": "hi"}));
        assert_eq!((body["temperature"].as_f64(), body["max_tokens"].as_u64()), (Some(0.1), Some(300)));
        assert_eq!(parse_chat_content(br#"{"choices":[{"message":{"role":"assistant","content":"1. x"}}]}"#).unwrap(), "1. x");
        assert!(parse_chat_content(br#"{"choices":[]}"#).is_err());
    }

    #[test]
    fn local_transport_refuses_remote_and_https() {
        let err = |url: &str| LocalHttp.post_json(url, &[], b"{}", Duration::from_secs(1)).unwrap_err();
        assert!(matches!(err("https://127.0.0.1/v1"), SpeechError::Unsupported(_)));
        assert!(matches!(err("http://example.com/v1"), SpeechError::Unsupported(_)));
        assert!(matches!(err("nonsense"), SpeechError::Unsupported(_)));
    }

    #[test]
    fn chat_client_over_a_real_local_socket_sends_the_key() {
        let reply = json!({"choices": [{"message": {"content": "1. Ciao\n2. Addio"}}]}).to_string();
        let (port, server) = serve_once(ok_json(&reply));
        let mut client = ChatClient::new(Arc::new(LocalHttp), &format!("http://127.0.0.1:{port}"), "gemma");
        client.api_key = Some("sk-test".into());
        let got = client.translate_batch(&s(&["ctx"]), &s(&["Hello", "Bye"]), "Italian").unwrap();
        assert_eq!(got, ["Ciao", "Addio"]);
        let req = String::from_utf8_lossy(&server.join().unwrap()).into_owned();
        assert!(req.starts_with("POST /v1/chat/completions HTTP/1.1"));
        assert!(req.contains("Authorization: Bearer sk-test\r\n") && req.contains("> ctx"));
    }

    struct Scripted(Mutex<Vec<Result<String, SpeechError>>>, Mutex<Vec<String>>);

    impl HttpTransport for Scripted {
        fn post_json(&self, _url: &str, _headers: &[(String, String)], body: &[u8], _timeout: Duration) -> Result<HttpResponse, SpeechError> {
            let v: Value = serde_json::from_slice(body).unwrap();
            self.1.lock().unwrap().push(v["messages"][0]["content"].as_str().unwrap().to_string());
            self.0.lock().unwrap().remove(0).map(|content| HttpResponse { status: 200, headers: vec![], body: json!({"choices": [{"message": {"content": content}}]}).to_string().into_bytes() })
        }
    }

    fn scripted(answers: Vec<Result<String, SpeechError>>) -> (ChatClient, Arc<Scripted>) {
        let t = Arc::new(Scripted(Mutex::new(answers), Mutex::new(Vec::new())));
        (ChatClient::new(t.clone(), "http://x", "m"), t)
    }

    fn cues(n: usize) -> Vec<Cue> {
        (0..n).map(|i| Cue::new(i as f64, i as f64 + 0.5, format!("line {i}"))).collect()
    }

    #[test]
    fn translate_cues_batches_ten_with_two_lines_of_context_and_keeps_timings() {
        let answer = |n: usize, from: usize| Ok((1..=n).map(|i| format!("{i}. riga {}", from + i - 1)).collect::<Vec<_>>().join("\n"));
        let (client, t) = scripted(vec![answer(10, 0), answer(3, 10)]);
        let mut done = Vec::new();
        let out = client.translate_cues(&cues(13), "Italian", |n| done.push(n)).unwrap();
        assert_eq!(done, [10, 13]);
        assert_eq!((out[12].start, out[12].end, out[12].text.as_str()), (12.0, 12.5, "riga 12"));
        let prompts = t.1.lock().unwrap();
        assert!(!prompts[0].contains("Context (do not translate)"));
        assert!(prompts[1].contains("Context (do not translate):\n> line 8\n> line 9\n\nLines to translate:\n1. line 10\n"));
    }

    #[test]
    fn a_cloud_body_has_no_limit_and_no_temperature_and_earlier_lines_are_context() {
        let body: Value = serde_json::from_slice(&chat_body_with("m", "hi", None, None)).unwrap();
        assert!(body.get("temperature").is_none() && body.get("max_tokens").is_none());
        let (client, t) = scripted(vec![Ok("1. uno".into())]);
        let before = cues(2);
        let out = client.translate_cues_after(&before, &[Cue::new(9.0, 9.5, "next")], "Italian", |_| {}).unwrap();
        assert_eq!(out[0].text, "uno");
        assert!(t.1.lock().unwrap()[0].contains("> line 0\n> line 1\n"));
    }

    #[test]
    fn a_broken_batch_is_redone_line_by_line() {
        let (client, t) = scripted(vec![Ok("1. only one".into()), Ok("1. uno".into()), Ok("garbage\n7. x".into())]);
        let out = client.translate_cues(&cues(2), "Italian", |_| {}).unwrap();
        // The second single line also fails to map: it is kept untranslated.
        assert_eq!(out.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["uno", "line 1"]);
        assert_eq!(t.1.lock().unwrap().len(), 3);
    }

    #[test]
    fn a_line_that_stays_untranslated_is_flagged_so_that_it_can_be_retried() {
        let (client, _t) = scripted(vec![Ok("1. only one".into()), Ok("1. uno".into()), Ok("garbage\n7. x".into())]);
        let out = client.translate_cues_detailed(&[], &cues(2), "Italian", |_| {}).unwrap();
        assert_eq!(out.iter().map(|t| (t.cue.text.as_str(), t.done)).collect::<Vec<_>>(), [("uno", true), ("line 1", false)]);
        let (client, _t) = scripted(vec![Ok("1. uno\n2. due".into())]);
        assert!(client.translate_cues_detailed(&[], &cues(2), "Italian", |_| {}).unwrap().iter().all(|t| t.done));
    }

    #[test]
    fn transport_errors_stop_the_translation() {
        let (client, _t) = scripted(vec![Err(SpeechError::Timeout)]);
        assert_eq!(client.translate_cues(&cues(3), "Italian", |_| {}).unwrap_err(), SpeechError::Timeout);
    }
}
