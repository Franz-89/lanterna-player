use super::*;

/// Cues of three seconds, one right after the other.
fn cues(texts: &[&str]) -> Vec<Cue> {
    texts
        .iter()
        .enumerate()
        .map(|(i, t)| Cue::new(i as f64 * 3.0, i as f64 * 3.0 + 3.0, *t))
        .collect()
}

/// The lines each sentence is on.
fn lines(texts: &[&str]) -> Vec<Range<usize>> {
    let cues = cues(texts);
    lines_of(&cues)
}

fn lines_of(cues: &[Cue]) -> Vec<Range<usize>> {
    let all = Sentences::read(cues).split(cues);
    all.into_iter().map(|s| s.lines).collect()
}

/// `answers` to the sentences of `texts`, shared out.
fn shared(texts: &[&str], answers: &[&str]) -> Vec<Option<String>> {
    let cues = cues(texts);
    let sentences = Sentences::read(&cues).split(&cues);
    assert_eq!(sentences.len(), answers.len(), "{sentences:?}");
    let answers: Vec<String> = answers.iter().map(|a| a.to_string()).collect();
    let out = share_out(&cues, &sentences, &answers);
    assert!(out.iter().map(|(l, _)| *l).eq(0..cues.len()), "{out:?}");
    out.into_iter().map(|(_, text)| text).collect()
}

fn all(texts: Vec<Option<String>>) -> Vec<String> {
    texts.into_iter().map(Option::unwrap).collect()
}

#[test]
fn a_sentence_cut_over_several_lines_is_found_wherever_it_starts() {
    let text = cues(&[
        "Good morning, and welcome to the old lighthouse. My",
        "grandfather kept the lamp here for 32 years.",
        "People often ask me if he was lonely. I don't think he was.",
        "He had the sea,",
        "the birds, and a small radio that worked only when it",
        "rained.",
    ]);
    let got = Sentences::read(&text).split(&text);
    let got: Vec<_> = got
        .iter()
        .map(|s| (s.text.as_str(), s.lines.clone()))
        .collect();
    assert_eq!(
        got,
        [
            ("Good morning, and welcome to the old lighthouse.", 0..1),
            ("My grandfather kept the lamp here for 32 years.", 0..2),
            // Nothing runs on into this line or out of it: it stays as it is.
            (
                "People often ask me if he was lonely. I don't think he was.",
                2..3
            ),
            (
                "He had the sea, the birds, and a small radio that worked only when it rained.",
                3..6
            ),
        ]
    );
    // A capital letter after a line that does not end its sentence: a name, or a German noun.
    assert_eq!(
        lines(&["Er kam aus", "Berlin zurück.", "Gut."]),
        [0..2, 2..3]
    );
    assert_eq!(lines(&["他住在这里", "三十二年。", "好。"]), [0..2, 2..3]);
    assert!(lines(&[]).is_empty());
}

#[test]
fn a_closing_quote_after_the_full_stop_still_ends_the_sentence() {
    assert_eq!(lines(&["He said \"no.\"", "then he left."]), [0..1, 1..2]);
}

#[test]
fn text_without_full_stops_says_nothing_about_sentences() {
    assert_eq!(lines(&["你好", "我走了", "你去哪？"]), [0..1, 1..2, 2..3]);
    assert_eq!(lines(&["hello there", "i am leaving"]), [0..1, 1..2]);
    // One full stop in a text that hardly uses them.
    assert_eq!(lines(&["a", "b", "c", "d", "e", "f."]).len(), 6);
}

#[test]
fn an_ellipsis_a_dash_or_a_colon_ends_the_sentence_unless_a_small_letter_follows() {
    for end in ["…", "...", " -", "—", ":"] {
        let first = format!("I was going{end}");
        assert_eq!(lines(&[&first, "home.", "No."]), [0..2, 2..3], "{end}");
        assert_eq!(lines(&[&first, "Stop it."]), [0..1, 1..2], "{end}");
    }
}

#[test]
fn dialogue_sounds_songs_and_formatted_lines_stay_on_their_own() {
    for line in [
        "- Hi\n- Hello",
        "[door opens]",
        "(sighs)",
        "♪ la la la",
        "<i>far away</i>",
        "{\\an8}above",
    ] {
        assert_eq!(lines(&["He went", line, "home."]).len(), 3, "{line}");
    }
}

#[test]
fn text_whose_sentences_end_inside_the_lines_is_punctuated_too() {
    assert_eq!(
        lines(&["One. Two is", "long. Three is", "long. Four is", "long and"]),
        [0..1, 0..2, 1..3, 2..4]
    );
}

#[test]
fn a_title_does_not_end_a_sentence() {
    assert_eq!(
        lines(&["I met Mr. Hall and Dr.", "Watson. We spoke."]),
        [0..2, 1..2]
    );
    assert_eq!(
        lines(&["It cost 3.50 at the", "St. James. Yes."]),
        [0..2, 1..2]
    );
}

#[test]
fn lines_far_apart_or_on_screen_together_are_not_one_sentence() {
    let mut paused = cues(&["He went", "home."]);
    paused[1].start += MAX_PAUSE + 0.1;
    assert_eq!(lines_of(&paused), [0..1, 1..2]);
    paused[1].start = 0.0;
    assert_eq!(lines_of(&paused), [0..1, 1..2]);
}

#[test]
fn many_lines_without_punctuation_are_not_one_sentence() {
    let mut song = vec!["He sang. La", "la"];
    song.extend(vec!["la"; MAX_LINES - 1]);
    song.extend(["Yes.", "No."]);
    let got = lines(&song);
    assert_eq!(got.len(), song.len() + 1, "{got:?}");
    assert_eq!(got[..3], [0..1, 0..1, 1..2]);
    let answers: Vec<String> = (0..got.len()).map(|i| format!("r{i}.")).collect();
    let answers: Vec<&str> = answers.iter().map(String::as_str).collect();
    let got = all(shared(&song, &answers));
    assert_eq!(got[..2], ["r0. r1.", "r2."]);
}

#[test]
fn a_translation_is_shared_out_near_the_cuts_of_the_original_and_at_the_punctuation() {
    assert_eq!(
        all(shared(
            &[
                "Good morning, and welcome to the old lighthouse. My",
                "grandfather kept the lamp here for 32 years.",
            ],
            &[
                "Buongiorno e benvenuti al vecchio faro.",
                "Mio nonno ha tenuto la lampada qui per 32 anni.",
            ],
        )),
        [
            "Buongiorno e benvenuti al vecchio faro.",
            "Mio nonno ha tenuto la lampada qui per 32 anni.",
        ]
    );
    assert_eq!(
        all(shared(
            &[
                "He had the sea,",
                "the birds, and a small radio that worked only when it",
                "rained.",
            ],
            &["Aveva il mare, gli uccelli e una piccola radio che funzionava solo quando pioveva."],
        )),
        [
            "Aveva il mare,",
            "gli uccelli e una piccola radio che funzionava solo quando",
            "pioveva.",
        ]
    );
}

#[test]
fn a_line_on_its_own_keeps_the_rows_of_its_answer() {
    assert_eq!(all(shared(&["One\ntwo."], &["Uno\ndue."])), ["Uno\ndue."]);
}

#[test]
fn every_line_gets_some_text_or_there_is_no_share() {
    let two = ["a", "a very much longer second line."];
    assert_eq!(all(shared(&two, &["Uno due"])), ["Uno", "due"]);
    assert_eq!(shared(&two, &["Uno"]), [None, None]);
}

#[test]
fn text_without_spaces_is_cut_between_characters_never_before_punctuation() {
    assert_eq!(
        all(shared(
            &["Grandfather", "kept it. I", "left."],
            &["祖父在这里守灯，守了三十二年。", "我走了。"]
        )),
        ["祖父在这里守灯，", "守了三十二年。", "我走了。"]
    );
    assert_eq!(shared(&["The", "lamp."], &["灯。"]), [None, None]);
}

#[test]
fn japanese_is_cut_where_a_word_begins() {
    assert_eq!(
        all(shared(
            &["He climbed the steps with", "a can in his hand."],
            &["彼は両手に油缶を持ち階段を上った。"]
        )),
        ["彼は両手に油缶を持ち", "階段を上った。"]
    );
}

#[test]
fn a_line_that_was_on_two_rows_gets_two_rows() {
    let got = all(shared(
        &[
            "Every evening he\nclimbed the steps",
            "with a can of oil in each hand.",
        ],
        &["Ogni sera saliva i gradini con una lattina di olio in ogni mano."],
    ));
    assert_eq!(got[0].lines().count(), 2, "{got:?}");
    assert_eq!(got[1].lines().count(), 1, "{got:?}");
}

#[test]
fn the_sentence_still_open_where_the_text_ends_is_found() {
    let covered = [(0.0, 9.0)];
    let open = cues(&["One.", "He had", "the sea and"]);
    let s = Sentences::read(&open);
    assert_eq!(s.unfinished(&open, &covered, 60.0), [(3.0, 9.0)]);
    // The line where it starts waits with it.
    let inside = cues(&["One.", "Two. He had", "the sea and"]);
    assert_eq!(
        Sentences::read(&inside).unfinished(&inside, &covered, 60.0),
        [(3.0, 9.0)]
    );
    // The file ends there, or a silence came after the line.
    assert!(s.unfinished(&open, &covered, 9.0).is_empty());
    assert!(s.unfinished(&open, &[(0.0, 20.0)], 60.0).is_empty());
    let closed = cues(&["One.", "He had", "the sea."]);
    assert!(
        Sentences::read(&closed)
            .unfinished(&closed, &covered, 60.0)
            .is_empty()
    );
}
