//! Subtitle translation through a local chat server (`llama-server` on loopback). The transport is
//! a trait: core provides plain HTTP to loopback (`LocalHttp`), and tests can plug in scripted fakes.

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
    if base.ends_with("/v1") { format!("{base}/chat/completions") } else { format!("{base}/v1/chat/completions") }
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
            // Prose after an empty entry must not make it a translation.
            None if out.last().is_some_and(String::is_empty) => return bad("an empty line".into()),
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

/// The request body of one chat completion for the local server, with a token cap and low temperature.
pub fn chat_body(model: &str, prompt: &str, max_tokens: u32) -> Vec<u8> {
    json!({
        "model": model,
        "messages": [{"role": "user", "content": prompt}],
        "stream": false,
        "temperature": 0.1,
        "max_tokens": max_tokens,
    })
    .to_string()
    .into_bytes()
}

/// The text of a chat completion answer and whether the server cut it short.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatReply {
    pub content: String,
    /// `finish_reason` is `length`: the token cap ended the answer, so its last line may be partial.
    pub truncated: bool,
}

/// `choices[0].message.content` and `choices[0].finish_reason` of a chat completion answer.
pub fn parse_chat_reply(body: &[u8]) -> Result<ChatReply, SpeechError> {
    let json: Value = serde_json::from_slice(body).map_err(|e| SpeechError::Parse(e.to_string()))?;
    let content = json
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| SpeechError::Parse("no message in the answer".into()))?;
    let truncated = json.pointer("/choices/0/finish_reason").and_then(Value::as_str) == Some("length");
    Ok(ChatReply { content, truncated })
}

/// `choices[0].message.content` of a chat completion answer.
pub fn parse_chat_content(body: &[u8]) -> Result<String, SpeechError> {
    parse_chat_reply(body).map(|r| r.content)
}

fn max_tokens_for(lines: &[String]) -> u32 {
    let chars: usize = lines.iter().map(|l| l.chars().count()).sum();
    (chars + 32 * lines.len()).clamp(256, 4096) as u32
}

/// A local chat server to translate with.
#[derive(Clone)]
pub struct ChatClient {
    pub transport: Arc<dyn HttpTransport>,
    /// For example `http://127.0.0.1:8081`.
    pub base_url: String,
    pub model: String,
    pub timeout: Duration,
}

impl ChatClient {
    pub fn new(transport: Arc<dyn HttpTransport>, base_url: &str, model: &str) -> Self {
        Self { transport, base_url: base_url.to_string(), model: model.to_string(), timeout: Duration::from_secs(120) }
    }

    /// One user message in, the answer text out.
    pub fn complete(&self, prompt: &str, max_tokens: u32) -> Result<String, SpeechError> {
        self.complete_reply(prompt, max_tokens).map(|r| r.content)
    }

    /// Like [`Self::complete`], saying whether the answer was cut short.
    pub fn complete_reply(&self, prompt: &str, max_tokens: u32) -> Result<ChatReply, SpeechError> {
        let body = chat_body(&self.model, prompt, max_tokens);
        let response = self.transport.post_json(&chat_url(&self.base_url), &[], &body, self.timeout)?.error_for_status()?;
        parse_chat_reply(&response.body)
    }

    /// Translates a batch (up to [`BATCH_LINES`]) with the given context lines. `BadBatch` means
    /// the answer did not match; see [`parse_batch`].
    pub fn translate_batch(&self, context: &[String], lines: &[String], target_name: &str) -> Result<Vec<String>, SpeechError> {
        let reply = self.complete_reply(&build_prompt(context, lines, target_name), max_tokens_for(lines))?;
        if reply.truncated {
            return Err(SpeechError::BadBatch("the answer was cut short".into()));
        }
        parse_batch(&reply.content, lines.len())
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
        assert_eq!(chat_url("http://127.0.0.1:8081/v1/"), "http://127.0.0.1:8081/v1/chat/completions");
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
    fn prose_after_an_empty_entry_does_not_fill_it() {
        for (answer, n) in [("1. a\n2.\nsome prose\n3. c", 3), ("1.\nprose", 1), ("1. a\n2.\n", 2)] {
            assert!(matches!(parse_batch(answer, n), Err(SpeechError::BadBatch(_))), "{answer:?}");
        }
        // A wrapped line after a filled entry still joins it.
        assert_eq!(parse_batch("1. a\nb", 1).unwrap(), ["a\nb"]);
    }

    #[test]
    fn a_truncated_answer_is_a_bad_batch_even_with_the_right_count() {
        struct Fixed(Vec<u8>);
        impl HttpTransport for Fixed {
            fn post_json(&self, _: &str, _: &[(String, String)], _: &[u8], _: Duration) -> Result<HttpResponse, SpeechError> {
                Ok(HttpResponse { status: 200, headers: vec![], body: self.0.clone() })
            }
        }
        let full = (1..=10).map(|i| format!("{i}. riga {i}")).collect::<Vec<_>>().join("\n");
        let lines: Vec<String> = (1..=10).map(|i| format!("line {i}")).collect();
        let reply = |finish: &str| json!({"choices": [{"message": {"content": full}, "finish_reason": finish}]}).to_string().into_bytes();
        assert!(parse_chat_reply(&reply("length")).unwrap().truncated);
        assert!(!parse_chat_reply(&reply("stop")).unwrap().truncated);
        assert!(!parse_chat_reply(br#"{"choices":[{"message":{"content":"x"}}]}"#).unwrap().truncated);
        for (finish, ok) in [("length", false), ("stop", true)] {
            let client = ChatClient::new(Arc::new(Fixed(reply(finish))), "http://x", "m");
            let got = client.translate_batch(&[], &lines, "Italian");
            assert_eq!(got.is_ok(), ok, "{finish}: {got:?}");
            if !ok {
                assert!(matches!(got, Err(SpeechError::BadBatch(_))));
            }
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
    fn local_transport_does_not_follow_redirects() {
        let raw = b"HTTP/1.1 307 Temporary Redirect\r\nLocation: http://127.0.0.1:9/other\r\nContent-Length: 0\r\n\r\n".to_vec();
        let (port, server) = serve_once(raw);
        let resp = LocalHttp
            .post_json(&format!("http://127.0.0.1:{port}/v1/chat/completions"), &[], b"{}", Duration::from_secs(5))
            .unwrap();
        assert_eq!(resp.status, 307);
        assert_eq!(resp.header("location"), Some("http://127.0.0.1:9/other"));
        assert!(matches!(resp.error_for_status(), Err(SpeechError::Status { code: 307, .. })));
        let req = String::from_utf8_lossy(&server.join().unwrap()).into_owned();
        assert!(req.starts_with("POST /v1/chat/completions HTTP/1.1"));
    }

    #[test]
    fn chat_client_over_a_real_local_socket() {
        let reply = json!({"choices": [{"message": {"content": "1. Ciao\n2. Addio"}}]}).to_string();
        let (port, server) = serve_once(ok_json(&reply));
        let client = ChatClient::new(Arc::new(LocalHttp), &format!("http://127.0.0.1:{port}"), "gemma");
        let got = client.translate_batch(&s(&["ctx"]), &s(&["Hello", "Bye"]), "Italian").unwrap();
        assert_eq!(got, ["Ciao", "Addio"]);
        let req = String::from_utf8_lossy(&server.join().unwrap()).into_owned();
        assert!(req.starts_with("POST /v1/chat/completions HTTP/1.1"));
        assert!(!req.to_lowercase().contains("authorization:") && req.contains("> ctx"));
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
    fn earlier_lines_are_sent_as_context() {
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
