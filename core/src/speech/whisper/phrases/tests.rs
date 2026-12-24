use serde_json::{Value, json};

use super::super::parse_transcript;
use crate::speech::request::Phrases;
use crate::speech::srt::Cue;

const LIMITS: Phrases = Phrases {
    max_width: 60,
    max_secs: 12.0,
};

fn answer(language: &str, segments: &[Value]) -> Vec<u8> {
    json!({ "language": language, "segments": segments })
        .to_string()
        .into_bytes()
}

fn segment(start: f64, end: f64, text: &str) -> Value {
    json!({ "start": start, "end": end, "text": format!(" {text}") })
}

/// A segment with words, each given with the time it starts at.
fn timed(start: f64, end: f64, words: &[(&str, f64)]) -> Value {
    let text: String = words.iter().map(|w| w.0).collect();
    let words: Vec<Value> = words
        .iter()
        .map(|&(word, at)| json!({ "word": word, "start": at }))
        .collect();
    json!({ "start": start, "end": end, "text": text, "words": words })
}

fn heard(language: &str, segments: &[Value]) -> Vec<Cue> {
    parse_transcript(&answer(language, segments), Some(400), Some(LIMITS))
        .unwrap()
        .segments
}

fn texts(cues: &[Cue]) -> Vec<&str> {
    cues.iter().map(|c| c.text.as_str()).collect()
}

#[test]
fn a_line_without_a_letter_or_a_digit_is_no_line() {
    let cues = heard(
        "en",
        &[
            segment(0.0, 2.2, "."),
            segment(2.2, 4.0, "¶¶"),
            segment(4.0, 6.0, "- ..."),
            segment(6.0, 8.0, "1984."),
            segment(8.0, 10.0, "忘れぐさ"),
        ],
    );
    assert_eq!(texts(&cues), ["1984.", "忘れぐさ"]);
}

#[test]
fn an_invented_filler_does_not_show_up_alone() {
    for text in [
        "Bye.",
        "you",
        "Thank you",
        "Grazie a tutti.",
        "Music",
        "Musica",
        "ご視聴ありがとうございました",
    ] {
        for language in ["en", "it"] {
            let cues = heard(language, &[segment(0.0, 2.0, text)]);
            assert!(cues.is_empty(), "{text} alone in {language}");
            let cues = heard(
                language,
                &[segment(0.0, 2.0, text), segment(2.0, 4.0, "Bye.")],
            );
            assert!(cues.is_empty(), "{text} beside another filler");
        }
    }
}

#[test]
fn a_filler_said_between_other_speech_stays() {
    let cues = heard(
        "en",
        &[
            segment(0.0, 3.0, "I have to go now."),
            segment(3.0, 5.0, "Bye."),
            segment(5.0, 8.0, "See you on Monday."),
        ],
    );
    assert_eq!(
        texts(&cues),
        ["I have to go now.", "Bye.", "See you on Monday."]
    );
}

#[test]
fn a_sound_named_where_the_chunk_begins_is_no_speech() {
    let cues = heard(
        "it",
        &[
            segment(0.0, 2.16, "Musica"),
            segment(2.16, 7.0, "Nelle chiacchiere di chi dice"),
            segment(7.0, 9.0, "Musica."),
        ],
    );
    assert_eq!(texts(&cues), ["Nelle chiacchiere di chi dice", "Musica."]);
}

#[test]
fn a_long_line_is_cut_at_the_end_of_a_sentence_then_at_a_comma_then_between_words() {
    let sentence = "This is the first sentence of it. And here comes the second one, which is long";
    let cues = heard("en", &[segment(0.0, 8.0, sentence)]);
    assert_eq!(
        texts(&cues),
        [
            "This is the first sentence of it.",
            "And here comes the second one, which is long"
        ]
    );
    let comma = "one two three four five six seven, eight nine ten eleven twelve thirteen fourteen";
    let cues = heard("en", &[segment(0.0, 8.0, comma)]);
    assert_eq!(
        texts(&cues),
        [
            "one two three four five six seven,",
            "eight nine ten eleven twelve thirteen fourteen"
        ]
    );
    let words = "alpha bravo charlie delta echo foxtrot golf hotel india juliett kilo lima mike";
    let cues = heard("en", &[segment(0.0, 8.0, words)]);
    assert_eq!(
        texts(&cues),
        [
            "alpha bravo charlie delta echo foxtrot",
            "golf hotel india juliett kilo lima mike"
        ]
    );
}

#[test]
fn the_pieces_of_a_line_start_when_their_words_do() {
    let cues = heard(
        "en",
        &[timed(
            1.0,
            9.0,
            &[
                (" This is the first sentence", 1.0),
                (" of it.", 2.5),
                (" And here comes the second one,", 6.0),
                (" which is long", 8.0),
            ],
        )],
    );
    assert_eq!(cues.len(), 2);
    assert_eq!((cues[0].start, cues[0].end), (1.0, 6.0));
    assert_eq!((cues[1].start, cues[1].end), (6.0, 9.0));
}

#[test]
fn without_usable_word_times_the_pieces_share_the_time_by_their_length() {
    let words = "alpha bravo charlie delta echo foxtrot golf hotel india juliett kilo lima mike";
    let cues = heard("en", &[segment(10.0, 18.0, words)]);
    assert_eq!(cues[0].start, 10.0);
    assert_eq!(cues[1].end, 18.0);
    assert_eq!(cues[0].end, cues[1].start);
    assert!((cues[1].start - 14.0).abs() < 0.5, "{}", cues[1].start);
}

#[test]
fn a_line_that_lasts_too_long_is_cut_when_both_pieces_say_something() {
    let cues = heard(
        "en",
        &[segment(
            0.0,
            20.0,
            "the first half of what is said, the second half of it",
        )],
    );
    assert_eq!(cues.len(), 2);
    // Sung words held for long: too little text to cut.
    let cues = heard("en", &[segment(0.0, 20.0, "when I first met you")]);
    assert_eq!(cues.len(), 1);
}

#[test]
fn text_without_spaces_counts_twice_and_is_cut_at_its_punctuation() {
    let text = "一二三四五六七八九十一二三四五六七八九十。一二三四五六七八九十一二三四五";
    let cues = heard("zh", &[segment(0.0, 8.0, text)]);
    assert_eq!(cues.len(), 2);
    assert!(cues[0].text.ends_with('。'));
    assert_eq!(format!("{}{}", cues[0].text, cues[1].text), text);
}

/// Segments of one text, back to back, each lasting what is given.
fn repeated(text: &str, lasting: &[f64]) -> Vec<Value> {
    let mut at = 0.0;
    lasting
        .iter()
        .map(|&secs| {
            let start = at;
            at += secs;
            segment(start, at, text)
        })
        .collect()
}

#[test]
fn a_long_run_of_identical_lines_of_one_length_is_a_loop() {
    let mut segments = repeated("Italiani", &[2.0, 2.0, 2.0, 2.0, 2.0]);
    segments.push(segment(10.0, 12.0, "Con la valigia."));
    let cues = heard("it", &segments);
    assert_eq!(
        cues,
        vec![
            Cue::new(0.0, 10.0, "Italiani"),
            Cue::new(10.0, 12.0, "Con la valigia."),
        ]
    );
    // A first line of another length leaves the loop after it a loop.
    let cues = heard("it", &repeated("Italiani", &[3.0, 2.0, 2.0, 2.0, 2.0, 2.0]));
    assert_eq!(
        cues,
        vec![
            Cue::new(0.0, 3.0, "Italiani"),
            Cue::new(3.0, 13.0, "Italiani")
        ]
    );
}

#[test]
fn a_refrain_stays_whole() {
    // Three times, even of one length.
    let cues = heard("en", &repeated("Stay with me.", &[2.0, 2.0, 2.0]));
    assert_eq!(cues.len(), 3);
    // Six times, never twice as long.
    let lasting = [2.0, 2.4, 1.8, 2.6, 2.2, 3.0];
    let cues = heard("en", &repeated("Stay with me.", &lasting));
    assert_eq!(cues.len(), 6);
    // Five of one length with a breath between them.
    let segments: Vec<Value> = (0..5)
        .map(|i| {
            let at = f64::from(i) * 2.5;
            segment(at, at + 2.0, "Stay with me.")
        })
        .collect();
    assert_eq!(heard("en", &segments).len(), 5);
}

#[test]
fn a_fragment_joins_the_phrase_it_goes_on() {
    let cues = heard(
        "it",
        &[
            segment(0.0, 0.7, "mondana"),
            segment(0.7, 2.0, "la portiamo ovunque"),
            segment(2.0, 2.9, "quindi anche."),
            segment(2.9, 3.6, "Ciao"),
            segment(6.0, 6.5, "dopo"),
        ],
    );
    assert_eq!(
        cues,
        vec![
            Cue::new(0.0, 2.9, "mondana la portiamo ovunque quindi anche."),
            Cue::new(2.9, 3.6, "Ciao"),
            Cue::new(6.0, 6.5, "dopo"),
        ]
    );
}

#[test]
fn without_limits_the_lines_are_the_servers() {
    let long = "word ".repeat(40);
    let body = answer(
        "en",
        &[
            segment(0.0, 2.0, "."),
            segment(2.0, 30.0, long.trim()),
            segment(30.0, 31.0, "Bye."),
        ],
    );
    let cues = parse_transcript(&body, None, None).unwrap().segments;
    assert_eq!(texts(&cues), [".", long.trim(), "Bye."]);
}
