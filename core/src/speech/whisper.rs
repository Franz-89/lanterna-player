//! Client of whisper.cpp's `whisper-server` and the ffmpeg arguments that feed it.

#[cfg(test)]
use std::ffi::OsString;
#[cfg(test)]
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::SpeechError;
use super::http::{Field, http_get, http_post_multipart};
use super::request::Phrases;
use super::srt::Cue;
use crate::common::process::pcm::{PcmUse, pcm_args};
#[cfg(test)]
use crate::common::process::run_capture;
use phrases::phrases;
use wrap::wrap;

mod phrases;
mod wrap;

/// What the server heard in one chunk; cue times are relative to the chunk.
#[derive(Debug, Clone, PartialEq)]
pub struct Transcript {
    /// Detected language as ISO 639-1 when whisper said one.
    pub language: Option<String>,
    /// How sure whisper is of the language (0 to 1), when the server says.
    pub language_probability: Option<f64>,
    pub segments: Vec<Cue>,
}

/// Below this probability a detected language is not trusted: a chunk of music or noise guesses.
pub const MIN_LANGUAGE_PROBABILITY: f64 = 0.7;
/// A chunk with less text than this (in characters) is too little to settle the language of a film.
pub const MIN_TEXT_FOR_LANGUAGE: usize = 24;

impl Transcript {
    /// The detected language when it can be trusted: whisper was sure enough (a server that does not say is
    /// believed) and the chunk had real speech. Otherwise `None`, so the next chunk detects again.
    pub fn confident_language(&self) -> Option<&str> {
        let text: usize = self.segments.iter().map(|s| s.text.chars().count()).sum();
        let sure = self
            .language_probability
            .is_none_or(|p| p >= MIN_LANGUAGE_PROBABILITY);
        self.language
            .as_deref()
            .filter(|_| sure && text >= MIN_TEXT_FOR_LANGUAGE)
    }
}

/// Whole-segment texts whisper invents on silence or music, compared ignoring case and the
/// punctuation around them. Kept short on purpose: only what shows up in practice.
pub const HALLUCINATIONS: &[&str] = &[
    "Thank you.",
    "Thanks for watching!",
    "Sottotitoli creati dalla comunità Amara.org",
    "Sottotitoli a cura di QTSS",
    "[Musica]",
    "(music)",
    "*music*",
];

fn is_hallucination(text: &str) -> bool {
    let text = text.to_lowercase();
    HALLUCINATIONS.iter().any(|h| h.to_lowercase() == text)
}

/// The hallucinations that are also lines people say in English: kept when the speech is English
/// and other speech surrounds them, dropped when they are all a chunk has or the language is
/// another one.
fn is_plain_speech(text: &str) -> bool {
    let text = text.to_lowercase();
    HALLUCINATIONS[..2].iter().any(|h| h.to_lowercase() == text)
}

fn seconds(v: &Value) -> Option<f64> {
    v.as_f64().filter(|s| s.is_finite())
}

fn segment_cue(seg: &Value) -> Option<Cue> {
    let (start, end) = if let (Some(s), Some(e)) = (
        seg.get("start").and_then(seconds),
        seg.get("end").and_then(seconds),
    ) {
        (s, e)
    } else {
        let offsets = seg.get("offsets")?;
        (
            seconds(offsets.get("from")?)? / 1000.0,
            seconds(offsets.get("to")?)? / 1000.0,
        )
    };
    let text = seg.get("text")?.as_str()?.trim();
    (!text.is_empty() && end > start && start >= 0.0).then(|| Cue::new(start, end, text))
}

/// Parses a `verbose_json` answer: `segments[]` with seconds, or the older `transcription[]` with
/// `offsets` in milliseconds. Empty and hallucinated segments are dropped. With `limits` the lines are
/// those of a text read on its own (see [`phrases`]); without, the server's, where the ones longer
/// than `max_line` that it could not cut are wrapped (see [`wrap`]). `limits` comes with the length of
/// the chunk in seconds: no line is shaped past its end.
pub fn parse_transcript(
    body: &[u8],
    max_line: Option<u32>,
    limits: Option<(Phrases, f64)>,
) -> Result<Transcript, SpeechError> {
    let json: Value =
        serde_json::from_slice(body).map_err(|e| SpeechError::Parse(e.to_string()))?;
    let list = json
        .get("segments")
        .or_else(|| json.get("transcription"))
        .and_then(Value::as_array)
        .ok_or_else(|| SpeechError::Parse("no segments in the answer".into()))?;
    let language = json
        .get("language")
        .or_else(|| json.pointer("/result/language"))
        .and_then(Value::as_str)
        .map(crate::media::tracks::canonical_language)
        .filter(|l| !l.is_empty() && l != "auto");
    let language_probability = json
        .get("detected_language_probability")
        .and_then(Value::as_f64)
        .filter(|p| p.is_finite());
    let mut heard: Vec<(Cue, &Value)> = list
        .iter()
        .filter_map(|seg| Some((segment_cue(seg)?, seg)))
        .collect();
    let english = language.as_deref().is_some_and(|l| l == "en");
    let segments = if let Some((limits, length)) = limits {
        phrases(heard, english, limits, length)
    } else {
        // Other speech: a segment that is not itself one of the invented lines.
        let other_speech = heard.iter().any(|(c, _)| !is_hallucination(&c.text));
        heard.retain(|(c, _)| {
            !is_hallucination(&c.text) || (other_speech && english && is_plain_speech(&c.text))
        });
        heard
            .into_iter()
            .flat_map(|(cue, seg)| wrap(cue, seg, max_line))
            .collect()
    };
    Ok(Transcript {
        language,
        language_probability,
        segments,
    })
}

/// Recognizes one WAV chunk (16 kHz mono) on `whisper-server` at `127.0.0.1:<port>`. `language`
/// is an ISO 639-1 code, or `None` to detect it. A line ends between words only; `max_line` asks for
/// lines up to that many characters, `None` leaves their length to the server. What the server could
/// not cut is wrapped here, and `limits` shapes the lines (see [`parse_transcript`]).
pub fn transcribe(
    port: u16,
    wav: &[u8],
    language: Option<&str>,
    max_line: Option<u32>,
    limits: Option<(Phrases, f64)>,
    timeout: Duration,
) -> Result<Transcript, SpeechError> {
    let limit = max_line.map(|n| n.to_string());
    let mut fields = vec![
        Field {
            name: "file",
            filename: Some("chunk.wav"),
            content_type: Some("audio/wav"),
            data: wav,
        },
        Field::text("response_format", "verbose_json"),
        Field::text("temperature", "0.0"),
        Field::text(
            "language",
            language.filter(|l| !l.is_empty()).unwrap_or("auto"),
        ),
        Field::text("split_on_word", "true"),
    ];
    fields.extend(limit.as_deref().map(|n| Field::text("max_len", n)));
    let response =
        http_post_multipart(port, "/inference", &[], &fields, timeout)?.error_for_status()?;
    parse_transcript(&response.body, max_line, limits)
}

/// Waits until the server answers 200 (`/health`, else `/`), i.e. the model is loaded.
pub fn wait_ready(port: u16, timeout: Duration) -> Result<(), SpeechError> {
    let deadline = Instant::now() + timeout;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(SpeechError::Timeout);
        }
        let step = left.min(Duration::from_secs(2));
        match http_get(port, "/health", &[], step) {
            Ok(r) if r.status == 200 => return Ok(()),
            Ok(r)
                if r.status == 404
                    && http_get(port, "/", &[], step).is_ok_and(|r| r.status == 200) =>
            {
                return Ok(());
            }
            _ => std::thread::sleep(
                Duration::from_millis(200).min(deadline.saturating_duration_since(Instant::now())),
            ),
        }
    }
}

/// ffmpeg arguments that write `duration` seconds from `start` of the 0-based audio stream
/// `audio_track` as 16 kHz mono 16-bit WAV on stdout.
pub fn chunk_wav_args(
    ffmpeg_input: &str,
    start: f64,
    duration: f64,
    audio_track: u32,
) -> Vec<String> {
    pcm_args(
        ffmpeg_input.as_ref(),
        start,
        duration,
        &format!("0:a:{audio_track}"),
        PcmUse::Chunk,
    )
    .into_iter()
    .map(|arg| arg.to_string_lossy().into_owned())
    .chain(["-f", "wav", "-"].map(String::from))
    .collect()
}

/// Runs ffmpeg for one chunk and returns the WAV bytes. Blocks; call it from a worker thread.
/// The apps run ffmpeg through their own cancellable wrappers; this one serves the tests.
#[cfg(test)]
pub fn extract_chunk(
    ffmpeg: &Path,
    input: &Path,
    start: f64,
    duration: f64,
    audio_track: u32,
    timeout: Duration,
) -> Result<Vec<u8>, String> {
    let args: Vec<OsString> =
        chunk_wav_args(&input.to_string_lossy(), start, duration, audio_track)
            .into_iter()
            .map(OsString::from)
            .collect();
    let wav = run_capture(ffmpeg, &args, timeout)?;
    if wav.len() <= 44 {
        Err("no audio in this part".into())
    } else {
        Ok(wav)
    }
}

#[cfg(test)]
mod tests;
