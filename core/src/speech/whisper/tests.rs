use serde_json::Value;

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
    let t = parse_transcript(VERBOSE.as_bytes(), None, None).unwrap();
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
    let t = parse_transcript(OLD.as_bytes(), None, None).unwrap();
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
        parse_transcript(
            format!(r#"{{"language":"{l}","segments":[]}}"#).as_bytes(),
            None,
            None,
        )
        .unwrap()
        .language
    };
    assert_eq!(lang("en").as_deref(), Some("en"));
    assert_eq!(lang("german").as_deref(), Some("de"));
    assert_eq!(lang("auto"), None);
    assert_eq!(lang(""), None);
    assert_eq!(
        parse_transcript(br#"{"segments":[]}"#, None, None)
            .unwrap()
            .language,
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
        parse_transcript(body, None, None)
            .unwrap()
            .language_probability,
        Some(0.55)
    );
    assert_eq!(
        parse_transcript(br#"{"segments":[]}"#, None, None)
            .unwrap()
            .language_probability,
        None
    );
}

#[test]
fn rejects_other_shapes() {
    assert!(matches!(
        parse_transcript(b"not json", None, None),
        Err(SpeechError::Parse(_))
    ));
    assert!(matches!(
        parse_transcript(br#"{"text":"x"}"#, None, None),
        Err(SpeechError::Parse(_))
    ));
    assert!(
        parse_transcript(br#"{"segments":[{"start":"a"},{"text":1},5]}"#, None, None)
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
        parse_transcript(
            format!(r#"{{"language":"en","segments":[{segments}]}}"#).as_bytes(),
            None,
            None,
        )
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
        parse_transcript(italian.as_bytes(), None, None)
            .unwrap()
            .segments
            .len(),
        1
    );
    // A line that is never speech goes even among others.
    assert_eq!(said(&[line(0, "Hello."), line(2, "[Musica]")].join(",")), 1);
}

#[test]
fn transcribe_posts_the_chunk_and_reads_the_answer() {
    let (port, server) = serve_once(ok_json(VERBOSE));
    let t = transcribe(port, b"RIFFxxxx", None, None, None, Duration::from_secs(5)).unwrap();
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
    transcribe(port, b"x", Some("it"), None, None, Duration::from_secs(5)).unwrap();
    assert!(
        String::from_utf8_lossy(&server.join().unwrap()).contains("name=\"language\"\r\n\r\nit")
    );
}

/// The request the server receives for a chunk of lines at most `max_line` long.
fn sent(max_line: Option<u32>) -> String {
    let (port, server) = serve_once(ok_json(OLD));
    transcribe(port, b"x", None, max_line, None, Duration::from_secs(5)).unwrap();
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
        parse_transcript(body, None, None).unwrap().segments,
        vec![Cue::new(1.0, 2.0, "*music* playing next door")]
    );
}

#[test]
fn transcribe_reports_server_errors() {
    let (port, _s) = serve_once(b"HTTP/1.1 500 Oops\r\nContent-Length: 4\r\n\r\nboom".to_vec());
    assert_eq!(
        transcribe(port, b"x", None, None, None, Duration::from_secs(5)).unwrap_err(),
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

/// An answer with one segment from 0 to 10 s, whose words are `tokens`, token `i` starting at
/// `i + 0.5` s; without them when `timed` is false.
fn one_segment(tokens: &[&str], timed: bool) -> Vec<u8> {
    let words: Vec<Value> = tokens
        .iter()
        .enumerate()
        .map(|(i, word)| serde_json::json!({"word": word, "start": i as f64 + 0.5, "end": i + 1}))
        .collect();
    let mut segment = serde_json::json!({"start": 0.0, "end": 10.0, "text": tokens.concat()});
    if timed {
        segment["words"] = words.into();
    }
    serde_json::json!({"language": "ja", "segments": [segment]})
        .to_string()
        .into_bytes()
}

fn lines(tokens: &[&str], timed: bool, max_line: Option<u32>) -> Vec<Cue> {
    parse_transcript(&one_segment(tokens, timed), max_line, None)
        .unwrap()
        .segments
}

/// Ten tokens of seven characters: eight of them are 56, a ninth would pass 60.
const JAPANESE: [&str; 10] = ["こんにちは世界"; 10];

#[test]
fn a_long_line_without_spaces_is_cut_where_the_words_allow() {
    let got = lines(&JAPANESE, true, None);
    assert_eq!(
        got,
        vec![
            Cue::new(0.0, 8.5, JAPANESE[..8].concat()),
            Cue::new(8.5, 10.0, JAPANESE[8..].concat()),
        ]
    );
    let joined: String = got.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(joined, JAPANESE.concat());
}

#[test]
fn without_word_times_the_time_is_shared_by_characters() {
    let whole = JAPANESE.concat();
    let first: String = whole.chars().take(60).collect();
    let rest: String = whole.chars().skip(60).collect();
    let at = 10.0 * 60.0 / 70.0;
    let want = vec![Cue::new(0.0, at, &first), Cue::new(at, 10.0, &rest)];
    assert_eq!(lines(&JAPANESE, false, None), want);
    // Times that do not advance say nothing, but the words still say where to cut.
    let mut body: Value = serde_json::from_slice(&one_segment(&JAPANESE, true)).unwrap();
    body["segments"][0]["words"][8]["start"] = 0.0.into();
    let got = parse_transcript(body.to_string().as_bytes(), None, None).unwrap();
    let by_words = vec![
        Cue::new(0.0, 8.0, JAPANESE[..8].concat()),
        Cue::new(8.0, 10.0, JAPANESE[8..].concat()),
    ];
    assert_eq!(got.segments, by_words);
    // Words that are not the text say nothing.
    body["segments"][0]["words"] = serde_json::json!([{"word": "x", "start": 1.0}]);
    let got = parse_transcript(body.to_string().as_bytes(), None, None).unwrap();
    assert_eq!(got.segments, want);
}

#[test]
fn the_wrap_follows_the_limit_of_the_caller() {
    assert_eq!(lines(&JAPANESE, true, Some(400)).len(), 1);
    let long = ["こんにちは世界"; 60];
    let got = lines(&long, false, Some(400));
    let lengths: Vec<usize> = got.iter().map(|c| c.text.chars().count()).collect();
    assert_eq!(lengths, [400, 20]);
    let (port, _server) = serve_once(ok_json(
        std::str::from_utf8(&one_segment(&JAPANESE, true)).unwrap(),
    ));
    let got = transcribe(port, b"x", None, Some(400), None, Duration::from_secs(5)).unwrap();
    assert_eq!(got.segments.len(), 1);
}

#[test]
fn a_line_the_engine_could_wrap_is_left_alone() {
    assert_eq!(lines(&JAPANESE[..2], true, None).len(), 1);
    // Longer than the limit because its last word is kept whole.
    let spaced = [" Ciao", " a", " tutti", " quanti", " voi"].repeat(3);
    assert!(spaced.concat().chars().count() > 60);
    assert_eq!(lines(&spaced, true, None).len(), 1);
    assert_eq!(lines(&spaced, false, Some(5)).len(), 1);
    // A word of a script written with spaces is never parted, however long.
    let word = [" Donaudampf"].into_iter().chain(["schifffahrt"; 6]);
    assert_eq!(lines(&word.collect::<Vec<_>>(), true, None).len(), 1);
}

#[test]
fn a_run_without_spaces_is_cut_also_in_a_line_that_has_some() {
    let mut tokens = JAPANESE.to_vec();
    tokens.extend([" John", " Smith"]);
    let got: Vec<String> = lines(&tokens, true, None)
        .into_iter()
        .map(|c| c.text)
        .collect();
    assert_eq!(
        got,
        [
            JAPANESE[..8].concat(),
            format!("{} John Smith", JAPANESE[8..].concat())
        ]
    );
    // A Latin name inside Japanese stays whole, though the engine gives it in pieces.
    let mut tokens = vec!["こんにちは世界"; 8];
    tokens.extend(["L", "ib", "ri", "V", "ox", "です"]);
    let got = lines(&tokens, true, Some(58));
    assert_eq!(got.last().unwrap().text, "LibriVoxです");
}

#[test]
fn invented_lines_are_looked_for_in_whole_segments() {
    let mut tokens = vec!["こんにちは世界"; 8];
    tokens.extend(["こんにち", "(music)"]);
    let got = lines(&tokens, true, Some(60));
    assert_eq!(got.last().unwrap().text, "(music)");
}

#[test]
fn a_space_the_engine_went_past_does_not_keep_a_line_long() {
    // Two stretches under the limit and over it together: the engine meets the space too early.
    let mut tokens = JAPANESE[..6].to_vec();
    tokens.push(" ");
    tokens.extend(&JAPANESE[..4]);
    let got = lines(&tokens, true, None);
    assert!(got.len() > 1 && got.iter().all(|c| c.text.chars().count() <= 60));
}

#[test]
fn korean_and_typographic_marks_do_not_make_a_line_one_to_wrap() {
    let korean = [" 안녕하세", "요"].repeat(12);
    assert!(korean.concat().chars().count() > 60);
    assert_eq!(lines(&korean, true, None).len(), 1);
    let english = [" don’t", " —", " ♪", " stop"].repeat(5);
    assert!(english.concat().chars().count() > 60);
    assert_eq!(lines(&english, true, Some(20)).len(), 1);
}

fn texts(tokens: &[&str], timed: bool, max_line: u32) -> Vec<String> {
    lines(tokens, timed, Some(max_line))
        .into_iter()
        .map(|c| c.text)
        .collect()
}

#[test]
fn a_thai_line_keeps_marks_and_leading_vowels_with_their_consonant() {
    // Tokens that start with a mark or end with a vowel written before its consonant.
    let tokens = ["ที", "่นี", "่เ", "ก้าอี", "้ไ", "ม้ดี", "ม", "าก"].repeat(6);
    let mark =
        |c: char| matches!(c, '\u{0E31}' | '\u{0E33}'..='\u{0E3A}' | '\u{0E47}'..='\u{0E4E}');
    let leads = |c: char| matches!(c, '\u{0E40}'..='\u{0E44}');
    for timed in [true, false] {
        for limit in 3..20 {
            let got = texts(&tokens, timed, limit);
            assert!(got.len() > 1);
            assert_eq!(got.concat(), tokens.concat());
            for line in &got {
                assert!(!line.starts_with(mark), "{limit} {timed}: {got:?}");
                assert!(!line.ends_with(leads), "{limit} {timed}: {got:?}");
            }
        }
    }
}

#[test]
fn a_character_is_never_parted_from_what_is_written_on_it() {
    // A variation selector, a voicing mark in both widths, a joined pair, a stacked Khmer consonant.
    for cluster in [
        "葛\u{E0100}",
        "辻\u{FE00}",
        "か\u{3099}",
        "ｶ\u{FF9E}",
        "漢\u{200D}字",
        "ក\u{17D2}ក",
    ] {
        let whole = cluster.repeat(12);
        let singly: Vec<String> = whole.chars().map(String::from).collect();
        let tokens: Vec<&str> = singly.iter().map(String::as_str).collect();
        for timed in [true, false] {
            let got = texts(&tokens, timed, 5);
            assert_eq!(got.concat(), whole);
            assert!(got.len() > 1);
            for line in &got {
                assert_eq!(
                    line.replace(cluster, ""),
                    "",
                    "{cluster:?} {timed}: {got:?}"
                );
            }
        }
    }
}

#[test]
fn closing_punctuation_does_not_start_a_line() {
    // Exactly the limit, then a full stop: one line, one character over.
    let mut tokens = vec!["こんにちは世界"; 8];
    tokens.extend(["世界", "世界", "。"]);
    assert_eq!(tokens.concat().chars().count(), 61);
    for timed in [true, false] {
        assert_eq!(texts(&tokens, timed, 60), [tokens.concat()]);
    }
    for closer in [
        "、", "」", "』", "）", "】", "》", "…", "ー", "！", "？", "っ", "ャ", ".",
    ] {
        let got = texts(&["世界", "世界", closer, "世界"], true, 4);
        assert_eq!(
            got,
            [format!("世界世界{closer}"), "世界".to_string()],
            "{closer}"
        );
    }
}

#[test]
fn an_opening_bracket_does_not_end_a_line() {
    for opener in ["「", "『", "（", "【", "《"] {
        for timed in [true, false] {
            let got = texts(&["世", "界", "世", opener, "界", "世"], timed, 4);
            assert_eq!(
                got,
                ["世界世".to_string(), format!("{opener}界世")],
                "{opener}"
            );
        }
    }
}

#[test]
fn a_line_with_nowhere_to_cut_stays_whole() {
    assert_eq!(texts(&["。"; 20], true, 4), ["。".repeat(20)]);
    assert_eq!(texts(&["「"; 20], false, 4), ["「".repeat(20)]);
}
