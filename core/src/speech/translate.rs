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
    fn post_json(
        &self,
        url: &str,
        headers: &[(String, String)],
        body: &[u8],
        timeout: Duration,
    ) -> Result<HttpResponse, SpeechError>;
}

/// Plain HTTP to this PC (`127.0.0.1`, `localhost`, `[::1]`); refuses everything else.
#[derive(Debug, Clone, Copy, Default)]
pub struct LocalHttp;

impl HttpTransport for LocalHttp {
    fn post_json(
        &self,
        url: &str,
        headers: &[(String, String)],
        body: &[u8],
        timeout: Duration,
    ) -> Result<HttpResponse, SpeechError> {
        let parsed = parse_url(url)
            .ok_or_else(|| SpeechError::Unsupported(format!("not a usable URL: {url}")))?;
        if parsed.https || !is_loopback_host(&parsed.host) {
            return Err(SpeechError::Unsupported(
                "the built-in transport only speaks plain HTTP to this PC".into(),
            ));
        }
        let headers: Vec<(&str, &str)> = headers
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        http_post_json(parsed.port, &parsed.path, &headers, body, timeout)
    }
}

/// `<base>/v1/chat/completions`; a base that already ends in `/v1` is not doubled.
pub fn chat_url(base: &str) -> String {
    let base = base.trim().trim_end_matches('/');
    if base.ends_with("/v1") {
        format!("{base}/chat/completions")
    } else {
        format!("{base}/v1/chat/completions")
    }
}

fn flatten(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" / ")
}

/// The user message for one batch. Everything is in one message because Gemma has no system role.
/// Line breaks inside a cue travel as ` / `. `prompt_lines` is what the lines are called in the
/// request ("subtitle lines").
pub fn build_prompt(
    context: &[String],
    lines: &[String],
    target_name: &str,
    prompt_lines: &str,
) -> String {
    let mut p = format!(
        "Translate these numbered {prompt_lines} into {target_name}.\n\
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
    for line in answer
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("```"))
    {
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
    // Some models end a line with a separator that has nothing after it.
    for line in &mut out {
        let text = line
            .strip_suffix('/')
            .filter(|l| l.is_empty() || l.ends_with(' '));
        let text = text.unwrap_or(line);
        *line = text.strip_prefix("/ ").unwrap_or(text).trim().to_string();
    }
    if out.iter().any(|l| l.is_empty()) {
        return bad("an empty line".into());
    }
    Ok(out.into_iter().map(|l| l.replace(" / ", "\n")).collect())
}

/// A single line has no numbering to tell a translation from chatter ("Sure, here it is: ..."), so an
/// answer far longer than the line is refused: the caller keeps the original line instead.
fn check_single_answer(lines: &[String], answers: &[String]) -> Result<(), SpeechError> {
    if let ([line], [answer]) = (lines, answers) {
        let original = line.chars().count();
        if answer.chars().count() > (original * 3).max(original + 40) {
            return Err(SpeechError::BadBatch(
                "the answer for a single line is much longer than the line".into(),
            ));
        }
    }
    Ok(())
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
    let json: Value =
        serde_json::from_slice(body).map_err(|e| SpeechError::Parse(e.to_string()))?;
    let content = json
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| SpeechError::Parse("no message in the answer".into()))?;
    let truncated = json
        .pointer("/choices/0/finish_reason")
        .and_then(Value::as_str)
        == Some("length");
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
    /// What the lines are called in the prompt (see [`build_prompt`]).
    pub prompt_lines: &'static str,
    pub timeout: Duration,
    /// The key the server was started with (`--api-key`), sent as `Authorization: Bearer <key>`.
    pub api_key: Option<String>,
}

impl ChatClient {
    pub fn new(
        transport: Arc<dyn HttpTransport>,
        base_url: &str,
        model: &str,
        prompt_lines: &'static str,
    ) -> Self {
        Self {
            prompt_lines,
            transport,
            base_url: base_url.to_string(),
            model: model.to_string(),
            timeout: Duration::from_secs(120),
            api_key: None,
        }
    }

    /// Sends `Authorization: Bearer <key>` with every request.
    pub fn with_api_key(mut self, key: &str) -> Self {
        self.api_key = Some(key.to_string());
        self
    }

    /// One user message in, the answer text out.
    pub fn complete(&self, prompt: &str, max_tokens: u32) -> Result<String, SpeechError> {
        self.complete_reply(prompt, max_tokens).map(|r| r.content)
    }

    /// Like [`Self::complete`], saying whether the answer was cut short.
    pub fn complete_reply(&self, prompt: &str, max_tokens: u32) -> Result<ChatReply, SpeechError> {
        let body = chat_body(&self.model, prompt, max_tokens);
        let headers: Vec<(String, String)> = self
            .api_key
            .iter()
            .map(|k| ("Authorization".to_string(), format!("Bearer {k}")))
            .collect();
        let response = self
            .transport
            .post_json(&chat_url(&self.base_url), &headers, &body, self.timeout)?
            .error_for_status()?;
        parse_chat_reply(&response.body)
    }

    /// Translates a batch (up to [`BATCH_LINES`]) with the given context lines. `BadBatch` means
    /// the answer did not match; see [`parse_batch`].
    pub fn translate_batch(
        &self,
        context: &[String],
        lines: &[String],
        target_name: &str,
    ) -> Result<Vec<String>, SpeechError> {
        let reply = self.complete_reply(
            &build_prompt(context, lines, target_name, self.prompt_lines),
            max_tokens_for(lines),
        )?;
        if reply.truncated {
            return Err(SpeechError::BadBatch("the answer was cut short".into()));
        }
        let parsed = parse_batch(&reply.content, lines.len())?;
        check_single_answer(lines, &parsed)?;
        Ok(parsed)
    }

    /// Translates the cues keeping their timings, in batches of [`BATCH_LINES`] with the two
    /// previous original lines as context. A batch that does not map back is redone one line at a
    /// time; a single line that still does not is kept as it was. Transport errors stop it.
    /// `progress` gets the number of cues done so far.
    pub fn translate_cues(
        &self,
        cues: &[Cue],
        target_name: &str,
        progress: impl FnMut(usize),
    ) -> Result<Vec<Cue>, SpeechError> {
        self.translate_cues_after(&[], cues, target_name, progress)
    }

    /// Like [`Self::translate_cues`], with the lines that came `before` (already translated elsewhere)
    /// as context for the first batch. Only `cues` are translated and returned.
    pub fn translate_cues_after(
        &self,
        before: &[Cue],
        cues: &[Cue],
        target_name: &str,
        progress: impl FnMut(usize),
    ) -> Result<Vec<Cue>, SpeechError> {
        Ok(self
            .translate_cues_detailed(before, cues, target_name, progress)?
            .into_iter()
            .map(|t| t.cue)
            .collect())
    }

    /// Like [`Self::translate_cues_after`], saying for each line whether it was translated: a line that the
    /// model could not give back even on its own keeps its text and has `done == false`, so that the caller
    /// can try it again later instead of counting it as finished.
    pub fn translate_cues_detailed(
        &self,
        before: &[Cue],
        cues: &[Cue],
        target_name: &str,
        mut progress: impl FnMut(usize),
    ) -> Result<Vec<Translated>, SpeechError> {
        let mut out: Vec<Translated> = Vec::with_capacity(cues.len());
        let offset = before.len();
        let all: Vec<&Cue> = before.iter().chain(cues).collect();
        for (b, batch) in cues.chunks(BATCH_LINES).enumerate() {
            let first = b * BATCH_LINES;
            let context_of = |at: usize| -> Vec<String> {
                let at = at + offset;
                all[at.saturating_sub(CONTEXT_LINES)..at]
                    .iter()
                    .map(|c| c.text.clone())
                    .collect()
            };
            let lines: Vec<String> = batch.iter().map(|c| c.text.clone()).collect();
            let texts: Vec<(String, bool)> = match self.translate_batch(
                &context_of(first),
                &lines,
                target_name,
            ) {
                Ok(texts) => texts.into_iter().map(|t| (t, true)).collect(),
                Err(SpeechError::BadBatch(why)) => {
                    log::warn!(
                        "translation batch at cue {first} did not match ({why}); going line by line"
                    );
                    let mut texts = Vec::with_capacity(lines.len());
                    for (i, line) in lines.iter().enumerate() {
                        let one = self.translate_batch(
                            &context_of(first + i),
                            std::slice::from_ref(line),
                            target_name,
                        );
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
            out.extend(batch.iter().zip(texts).map(|(c, (text, done))| Translated {
                cue: Cue {
                    start: c.start,
                    end: c.end,
                    text,
                },
                done,
            }));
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

/// Why a translation request failed, in the terms the user needs: the on-screen message names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranslateFail {
    Network,
    Timeout,
    Server(u16),
    Other,
}

pub fn translate_failure(e: &SpeechError) -> TranslateFail {
    use SpeechError as E;
    match e {
        E::Status { code, .. } => TranslateFail::Server(*code),
        E::Timeout => TranslateFail::Timeout,
        E::Io(_) | E::Http(_) => TranslateFail::Network,
        E::Unsupported(_) | E::Parse(_) | E::BadBatch(_) => TranslateFail::Other,
    }
}

/// A failure that retrying cannot fix. The translation stops at once. An answer that cannot be
/// understood is always final, and so is a server that refuses (401, 403) or does not know the model
/// (404); a server that is busy or failing may answer the next request.
pub fn is_final(fail: TranslateFail) -> bool {
    match fail {
        TranslateFail::Network | TranslateFail::Timeout => false,
        TranslateFail::Server(code) => matches!(code, 401 | 403 | 404),
        TranslateFail::Other => true,
    }
}

/// What to say in the log about a failed request: the status and a fixed short reason, or the plain
/// description of a transport error. Never the body of an answer, which may repeat what was sent.
pub fn describe_failure(e: &SpeechError) -> String {
    match e {
        SpeechError::Status { code, .. } => {
            let reason = match code {
                401 => "key refused",
                403 => "forbidden",
                404 => "model or address not found",
                429 => "too many requests",
                300..=399 => "redirect not followed",
                500..=599 => "server error",
                _ => "request refused",
            };
            format!("status {code} ({reason})")
        }
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests;
