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
    assert_eq!(
        t.segments,
        vec![
            Cue::new(0.0, 2.5, "Ciao a tutti."),
            Cue::new(5.0, 6.25, "Grazie.")
        ]
    );
}

#[test]
fn parses_the_older_transcription_shape() {
    let t = parse_transcript(OLD.as_bytes()).unwrap();
    assert_eq!(t.language.as_deref(), Some("en"));
    assert_eq!(
        t.segments,
        vec![
            Cue::new(0.0, 2.0, "Hello there."),
            Cue::new(3.5, 5.25, "Bye.")
        ]
    );
}

#[test]
fn language_codes_names_and_auto() {
    let lang = |l: &str| {
        parse_transcript(format!(r#"{{"language":"{l}","segments":[]}}"#).as_bytes())
            .unwrap()
            .language
    };
    assert_eq!(lang("en").as_deref(), Some("en"));
    assert_eq!(lang("german").as_deref(), Some("de"));
    assert_eq!(lang("auto"), None);
    assert_eq!(lang(""), None);
    assert_eq!(
        parse_transcript(br#"{"segments":[]}"#).unwrap().language,
        None
    );
}

#[test]
fn a_language_is_trusted_only_when_whisper_is_sure_and_there_was_speech() {
    let speech = vec![Cue::new(0.0, 4.0, "Ciao a tutti, benvenuti a casa mia.")];
    let said = |p: Option<f64>, segments: Vec<Cue>| {
        Transcript {
            language: Some("it".into()),
            language_probability: p,
            segments,
        }
        .confident_language()
        .map(str::to_string)
    };
    assert_eq!(said(Some(0.99), speech.clone()).as_deref(), Some("it"));
    assert_eq!(said(None, speech.clone()).as_deref(), Some("it"));
    assert_eq!(said(Some(0.4), speech), None, "a doubtful guess");
    assert_eq!(said(Some(0.99), vec![]), None, "no speech");
    assert_eq!(
        said(Some(0.99), vec![Cue::new(0.0, 1.0, "Ah.")]),
        None,
        "a word is too little"
    );
    let body = br#"{"language":"italian","detected_language_probability":0.55,"segments":[]}"#;
    assert_eq!(
        parse_transcript(body).unwrap().language_probability,
        Some(0.55)
    );
    assert_eq!(
        parse_transcript(br#"{"segments":[]}"#)
            .unwrap()
            .language_probability,
        None
    );
}

#[test]
fn rejects_other_shapes() {
    assert!(matches!(
        parse_transcript(b"not json"),
        Err(SpeechError::Parse(_))
    ));
    assert!(matches!(
        parse_transcript(br#"{"text":"x"}"#),
        Err(SpeechError::Parse(_))
    ));
    assert!(
        parse_transcript(br#"{"segments":[{"start":"a"},{"text":1},5]}"#)
            .unwrap()
            .segments
            .is_empty()
    );
}

#[test]
fn hallucination_list_matches_whole_segments_only() {
    assert!(is_hallucination("[MUSICA]") && is_hallucination("thanks for watching!"));
    assert!(!is_hallucination("Thank you. Very much."));
}

#[test]
fn a_thank_you_between_other_speech_is_kept_and_a_lone_one_is_dropped() {
    let said = |segments: &str| {
        parse_transcript(format!(r#"{{"language":"en","segments":[{segments}]}}"#).as_bytes())
            .unwrap()
            .segments
            .len()
    };
    let line = |s: u32, text: &str| format!(r#"{{"start":{s},"end":{},"text":"{text}"}}"#, s + 1);
    assert_eq!(said(&line(0, "Thank you.")), 0);
    assert_eq!(
        said(&[line(0, "Here you are."), line(2, "Thank you.")].join(",")),
        2
    );
    // Invented lines alone are not speech around each other.
    assert_eq!(
        said(&[line(0, "Thank you."), line(2, "Thank you.")].join(",")),
        0
    );
    assert_eq!(
        said(&[line(0, "Thank you."), line(2, "[Musica]")].join(",")),
        0
    );
    // The same words in a film of another language are the invention.
    let italian = format!(
        r#"{{"language":"it","segments":[{},{}]}}"#,
        line(0, "Ecco."),
        line(2, "Thank you.")
    );
    assert_eq!(
        parse_transcript(italian.as_bytes()).unwrap().segments.len(),
        1
    );
    // A line that is never speech goes even among others.
    assert_eq!(said(&[line(0, "Hello."), line(2, "[Musica]")].join(",")), 1);
}

#[test]
fn transcribe_posts_the_chunk_and_reads_the_answer() {
    let (port, server) = serve_once(ok_json(VERBOSE));
    let t = transcribe(port, b"RIFFxxxx", None, None, Duration::from_secs(5)).unwrap();
    assert_eq!(t.segments.len(), 2);
    let req = String::from_utf8_lossy(&server.join().unwrap()).into_owned();
    assert!(req.starts_with("POST /inference HTTP/1.1"));
    assert!(req.contains(
        "name=\"file\"; filename=\"chunk.wav\"\r\nContent-Type: audio/wav\r\n\r\nRIFFxxxx"
    ));
    assert!(
        req.contains("name=\"response_format\"\r\n\r\nverbose_json")
            && req.contains("name=\"temperature\"\r\n\r\n0.0")
    );
    assert!(req.contains("name=\"language\"\r\n\r\nauto"));

    let (port, server) = serve_once(ok_json(OLD));
    transcribe(port, b"x", Some("it"), None, Duration::from_secs(5)).unwrap();
    assert!(
        String::from_utf8_lossy(&server.join().unwrap()).contains("name=\"language\"\r\n\r\nit")
    );
}

/// The request the server receives for a chunk of lines at most `max_line` long.
fn sent(max_line: Option<u32>) -> String {
    let (port, server) = serve_once(ok_json(OLD));
    transcribe(port, b"x", None, max_line, Duration::from_secs(5)).unwrap();
    String::from_utf8_lossy(&server.join().unwrap()).into_owned()
}

#[test]
fn words_are_never_split() {
    for max_line in [None, Some(400)] {
        assert!(sent(max_line).contains("name=\"split_on_word\"\r\n\r\ntrue\r\n"));
    }
}

#[test]
fn subtitles_send_no_line_limit() {
    assert!(!sent(None).contains("name=\"max_len\""));
}

#[test]
fn a_caller_can_ask_for_longer_lines() {
    assert!(sent(Some(400)).contains("name=\"max_len\"\r\n\r\n400\r\n"));
}

#[test]
fn a_music_mark_alone_is_dropped() {
    let body = br#"{"language":"en","segments":[{"start":0,"end":1,"text":" *Music*"},
        {"start":1,"end":2,"text":" *music* playing next door"}]}"#;
    assert_eq!(
        parse_transcript(body).unwrap().segments,
        vec![Cue::new(1.0, 2.0, "*music* playing next door")]
    );
}

#[test]
fn transcribe_reports_server_errors() {
    let (port, _s) = serve_once(b"HTTP/1.1 500 Oops\r\nContent-Length: 4\r\n\r\nboom".to_vec());
    assert_eq!(
        transcribe(port, b"x", None, None, Duration::from_secs(5)).unwrap_err(),
        SpeechError::Status {
            code: 500,
            body: "boom".into()
        }
    );
}

#[test]
fn wait_ready_accepts_health_and_falls_back_to_root() {
    let (port, _s) = serve_once(ok_json("{\"status\":\"ok\"}"));
    wait_ready(port, Duration::from_secs(5)).unwrap();
    let (port, _s) = serve_once(b"HTTP/1.1 503 Loading\r\nContent-Length: 0\r\n\r\n".to_vec());
    assert_eq!(
        wait_ready(port, Duration::from_millis(300)),
        Err(SpeechError::Timeout)
    );
    let closed = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    assert_eq!(
        wait_ready(closed, Duration::from_millis(300)),
        Err(SpeechError::Timeout)
    );
}

#[test]
fn ffmpeg_arguments() {
    let args = chunk_wav_args("C:/films/a.mkv", 90.0, 30.0, 1);
    let line = args.join(" ");
    assert_eq!(
        line,
        "-nostdin -hide_banner -loglevel error -ss 90.000 -t 30.000 -i C:/films/a.mkv -map 0:a:1? -vn -sn -dn -ac 1 -ar 16000 -c:a pcm_s16le -f wav -"
    );
    assert!(
        chunk_wav_args("x", -5.0, 1.5, 0)
            .join(" ")
            .contains("-ss 0.000 -t 1.500")
    );
}

#[test]
fn extract_chunk_reports_a_missing_ffmpeg() {
    let err = extract_chunk(
        Path::new("Z:/no/such/ffmpeg.exe"),
        Path::new("a.mkv"),
        0.0,
        30.0,
        0,
        Duration::from_secs(1),
    )
    .unwrap_err();
    assert!(err.contains("cannot run"));
}
