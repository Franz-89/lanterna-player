//! Client of whisper.cpp's `whisper-server` and the ffmpeg arguments that feed it.

use std::ffi::OsString;
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::SpeechError;
use super::http::{Field, http_get, http_post_multipart};
use super::srt::Cue;
use crate::cast::controller::run_capture;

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
        let sure = self.language_probability.is_none_or(|p| p >= MIN_LANGUAGE_PROBABILITY);
        self.language.as_deref().filter(|_| sure && text >= MIN_TEXT_FOR_LANGUAGE)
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
];

fn is_hallucination(text: &str) -> bool {
    HALLUCINATIONS.iter().any(|h| h.to_lowercase() == text.to_lowercase())
}

fn seconds(v: &Value) -> Option<f64> {
    v.as_f64().filter(|s| s.is_finite())
}

fn segment_cue(seg: &Value) -> Option<Cue> {
    let (start, end) = if let (Some(s), Some(e)) = (seg.get("start").and_then(seconds), seg.get("end").and_then(seconds)) {
        (s, e)
    } else {
        let offsets = seg.get("offsets")?;
        (seconds(offsets.get("from")?)? / 1000.0, seconds(offsets.get("to")?)? / 1000.0)
    };
    let text = seg.get("text")?.as_str()?.trim();
    (!text.is_empty() && !is_hallucination(text) && end > start && start >= 0.0).then(|| Cue::new(start, end, text))
}

/// Parses a `verbose_json` answer: `segments[]` with seconds, or the older `transcription[]` with
/// `offsets` in milliseconds. Empty and hallucinated segments are dropped.
pub fn parse_transcript(body: &[u8]) -> Result<Transcript, SpeechError> {
    let json: Value = serde_json::from_slice(body).map_err(|e| SpeechError::Parse(e.to_string()))?;
    let list = json.get("segments").or_else(|| json.get("transcription")).and_then(Value::as_array).ok_or_else(|| SpeechError::Parse("no segments in the answer".into()))?;
    let language = json
        .get("language")
        .or_else(|| json.pointer("/result/language"))
        .and_then(Value::as_str)
        .map(crate::tracks::canonical_language)
        .filter(|l| !l.is_empty() && l != "auto");
    let language_probability = json.get("detected_language_probability").and_then(Value::as_f64).filter(|p| p.is_finite());
    Ok(Transcript { language, language_probability, segments: list.iter().filter_map(segment_cue).collect() })
}

/// Recognizes one WAV chunk (16 kHz mono) on `whisper-server` at `127.0.0.1:<port>`. `language`
/// is an ISO 639-1 code, or `None` to detect it.
pub fn transcribe(port: u16, wav: &[u8], language: Option<&str>, timeout: Duration) -> Result<Transcript, SpeechError> {
    let fields = [
        Field { name: "file", filename: Some("chunk.wav"), content_type: Some("audio/wav"), data: wav },
        Field::text("response_format", "verbose_json"),
        Field::text("temperature", "0.0"),
        Field::text("language", language.filter(|l| !l.is_empty()).unwrap_or("auto")),
    ];
    let response = http_post_multipart(port, "/inference", &[], &fields, timeout)?.error_for_status()?;
    parse_transcript(&response.body)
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
            Ok(r) if r.status == 404 && http_get(port, "/", &[], step).is_ok_and(|r| r.status == 200) => return Ok(()),
            _ => std::thread::sleep(Duration::from_millis(200).min(deadline.saturating_duration_since(Instant::now()))),
        }
    }
}

/// ffmpeg arguments that write `duration` seconds from `start` of the 0-based audio stream
/// `audio_track` as 16 kHz mono 16-bit WAV on stdout.
pub fn chunk_wav_args(ffmpeg_input: &str, start: f64, duration: f64, audio_track: u32) -> Vec<String> {
    let mut args: Vec<String> = ["-nostdin", "-hide_banner", "-loglevel", "error"].map(String::from).into();
    args.extend(["-ss".into(), format!("{:.3}", start.max(0.0)), "-t".into(), format!("{:.3}", duration.max(0.0)), "-i".into(), ffmpeg_input.into()]);
    args.extend(["-map".into(), format!("0:a:{audio_track}?")]);
    args.extend(["-vn", "-sn", "-dn", "-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le", "-f", "wav", "-"].map(String::from));
    args
}

/// Runs ffmpeg for one chunk and returns the WAV bytes. Blocks; call it from a worker thread.
pub fn extract_chunk(ffmpeg: &Path, input: &Path, start: f64, duration: f64, audio_track: u32, timeout: Duration) -> Result<Vec<u8>, String> {
    let args: Vec<OsString> = chunk_wav_args(&input.to_string_lossy(), start, duration, audio_track).into_iter().map(OsString::from).collect();
    let wav = run_capture(ffmpeg, &args, timeout)?;
    if wav.len() <= 44 { Err("no audio in this part".into()) } else { Ok(wav) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speech::http::test_server::{ok_json, serve_once};

    const VERBOSE: &str = r#"{"task":"transcribe","language":"italian","duration":12.5,"text":" Ciao a tutti. Grazie.","segments":[
        {"id":0,"start":0.0,"end":2.5,"text":" Ciao a tutti.","tokens":[1,2],"avg_logprob":-0.2},
        {"id":1,"start":2.5,"end":4.0,"text":"   "},
        {"id":2,"start":4.0,"end":5.0,"text":" Thank you. "},
        {"id":3,"start":5.0,"end":6.25,"text":"Grazie."},
        {"id":4,"start":7.0,"end":7.0,"text":"zero length"}]}"#;

    const OLD: &str = r#"{"result":{"language":"en"},"transcription":[
        {"timestamps":{"from":"00:00:00,000","to":"00:00:02,000"},"offsets":{"from":0,"to":2000},"text":" Hello there."},
        {"offsets":{"from":2000,"to":3500},"text":"(MUSIC)"},
        {"offsets":{"from":3500,"to":5250},"text":" Bye."}]}"#;

    #[test]
    fn parses_verbose_json() {
        let t = parse_transcript(VERBOSE.as_bytes()).unwrap();
        assert_eq!(t.language.as_deref(), Some("it"));
        assert_eq!(t.segments, vec![Cue::new(0.0, 2.5, "Ciao a tutti."), Cue::new(5.0, 6.25, "Grazie.")]);
    }

    #[test]
    fn parses_the_older_transcription_shape() {
        let t = parse_transcript(OLD.as_bytes()).unwrap();
        assert_eq!(t.language.as_deref(), Some("en"));
        assert_eq!(t.segments, vec![Cue::new(0.0, 2.0, "Hello there."), Cue::new(3.5, 5.25, "Bye.")]);
    }

    #[test]
    fn language_codes_names_and_auto() {
        let lang = |l: &str| parse_transcript(format!(r#"{{"language":"{l}","segments":[]}}"#).as_bytes()).unwrap().language;
        assert_eq!(lang("en").as_deref(), Some("en"));
        assert_eq!(lang("german").as_deref(), Some("de"));
        assert_eq!(lang("auto"), None);
        assert_eq!(lang(""), None);
        assert_eq!(parse_transcript(br#"{"segments":[]}"#).unwrap().language, None);
    }

    #[test]
    fn a_language_is_trusted_only_when_whisper_is_sure_and_there_was_speech() {
        let speech = vec![Cue::new(0.0, 4.0, "Ciao a tutti, benvenuti a casa mia.")];
        let said = |p: Option<f64>, segments: Vec<Cue>| Transcript { language: Some("it".into()), language_probability: p, segments }.confident_language().map(str::to_string);
        assert_eq!(said(Some(0.99), speech.clone()).as_deref(), Some("it"));
        assert_eq!(said(None, speech.clone()).as_deref(), Some("it"));
        assert_eq!(said(Some(0.4), speech), None, "a doubtful guess");
        assert_eq!(said(Some(0.99), vec![]), None, "no speech");
        assert_eq!(said(Some(0.99), vec![Cue::new(0.0, 1.0, "Ah.")]), None, "a word is too little");
        let body = br#"{"language":"italian","detected_language_probability":0.55,"segments":[]}"#;
        assert_eq!(parse_transcript(body).unwrap().language_probability, Some(0.55));
        assert_eq!(parse_transcript(br#"{"segments":[]}"#).unwrap().language_probability, None);
    }

    #[test]
    fn rejects_other_shapes() {
        assert!(matches!(parse_transcript(b"not json"), Err(SpeechError::Parse(_))));
        assert!(matches!(parse_transcript(br#"{"text":"x"}"#), Err(SpeechError::Parse(_))));
        assert!(parse_transcript(br#"{"segments":[{"start":"a"},{"text":1},5]}"#).unwrap().segments.is_empty());
    }

    #[test]
    fn hallucination_list_matches_whole_segments_only() {
        assert!(is_hallucination("[MUSICA]") && is_hallucination("thanks for watching!"));
        assert!(!is_hallucination("Thank you. Very much."));
    }

    #[test]
    fn transcribe_posts_the_chunk_and_reads_the_answer() {
        let (port, server) = serve_once(ok_json(VERBOSE));
        let t = transcribe(port, b"RIFFxxxx", None, Duration::from_secs(5)).unwrap();
        assert_eq!(t.segments.len(), 2);
        let req = String::from_utf8_lossy(&server.join().unwrap()).into_owned();
        assert!(req.starts_with("POST /inference HTTP/1.1"));
        assert!(req.contains("name=\"file\"; filename=\"chunk.wav\"\r\nContent-Type: audio/wav\r\n\r\nRIFFxxxx"));
        assert!(req.contains("name=\"response_format\"\r\n\r\nverbose_json") && req.contains("name=\"temperature\"\r\n\r\n0.0"));
        assert!(req.contains("name=\"language\"\r\n\r\nauto"));

        let (port, server) = serve_once(ok_json(OLD));
        transcribe(port, b"x", Some("it"), Duration::from_secs(5)).unwrap();
        assert!(String::from_utf8_lossy(&server.join().unwrap()).contains("name=\"language\"\r\n\r\nit"));
    }

    #[test]
    fn transcribe_reports_server_errors() {
        let (port, _s) = serve_once(b"HTTP/1.1 500 Oops\r\nContent-Length: 4\r\n\r\nboom".to_vec());
        assert_eq!(transcribe(port, b"x", None, Duration::from_secs(5)).unwrap_err(), SpeechError::Status { code: 500, body: "boom".into() });
    }

    #[test]
    fn wait_ready_accepts_health_and_falls_back_to_root() {
        let (port, _s) = serve_once(ok_json("{\"status\":\"ok\"}"));
        wait_ready(port, Duration::from_secs(5)).unwrap();
        let (port, _s) = serve_once(b"HTTP/1.1 503 Loading\r\nContent-Length: 0\r\n\r\n".to_vec());
        assert_eq!(wait_ready(port, Duration::from_millis(300)), Err(SpeechError::Timeout));
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        assert_eq!(wait_ready(closed, Duration::from_millis(300)), Err(SpeechError::Timeout));
    }

    #[test]
    fn ffmpeg_arguments() {
        let args = chunk_wav_args("C:/films/a.mkv", 90.0, 30.0, 1);
        let line = args.join(" ");
        assert_eq!(line, "-nostdin -hide_banner -loglevel error -ss 90.000 -t 30.000 -i C:/films/a.mkv -map 0:a:1? -vn -sn -dn -ac 1 -ar 16000 -c:a pcm_s16le -f wav -");
        assert!(chunk_wav_args("x", -5.0, 1.5, 0).join(" ").contains("-ss 0.000 -t 1.500"));
    }

    #[test]
    fn extract_chunk_reports_a_missing_ffmpeg() {
        let err = extract_chunk(Path::new("Z:/no/such/ffmpeg.exe"), Path::new("a.mkv"), 0.0, 30.0, 0, Duration::from_secs(1)).unwrap_err();
        assert!(err.contains("cannot run"));
    }
}
