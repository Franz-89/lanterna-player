//! The lines of a text read on its own, as a transcript is, in place of those of a subtitle: what
//! whisper invents where nobody speaks is dropped, long lines are cut at the end of a phrase,
//! fragments join the phrase they go on, and a line repeated in a loop is said once.

use serde_json::Value;

use super::wrap::{breaks, timed_tokens, unspaced};
use super::{is_hallucination, is_plain_speech};
use crate::speech::request::Phrases;
use crate::speech::srt::Cue;

/// What whisper writes where nobody speaks and people also say: a line only among other speech.
const FILLERS: &[&str] = &[
    "bye",
    "you",
    "thank you",
    "grazie a tutti",
    "ご視聴ありがとうございました",
];
/// The names whisper gives to music it hears.
const SOUNDS: &[&str] = &["music", "musica", "música"];
/// A sound named this close to the start of a chunk describes what the chunk begins with.
const OPENING_SECS: f64 = 0.5;
/// The narrowest piece a line is cut into, where its cuts leave the choice.
const MIN_PIECE: usize = 20;
/// The shortest piece a line is cut into, in seconds: a shorter one would not last on screen.
const MIN_PIECE_SECS: f64 = 0.3;
/// The shortest line the run keeps (see [`crate::speech::planner::clip_to_chunk`]).
const MIN_SHOWN_SECS: f64 = 0.05;
/// Words a period follows without ending a sentence, in lowercase.
const ABBREVIATIONS: &[&str] = &[
    "mr", "mrs", "ms", "dr", "prof", "sr", "jr", "st", "mt", "vs", "sig", "dott", "ing", "avv",
    "arch", "gen", "col", "capt", "lt", "sgt", "rev", "hon", "fig", "vol", "pp", "nr", "ca",
    "approx", "sra", "bzw",
];
/// A line shorter than this is a fragment.
const FRAGMENT_SECS: f64 = 1.5;
/// The longest pause inside a phrase a fragment is joined across.
const JOIN_PAUSE: f64 = 0.3;
/// Identical lines in a row are a loop of the recognizer from this many on, when they also follow
/// each other without a pause and last the same: a refrain sung or said over is not that regular.
const LOOP_LINES: usize = 5;
/// The longest gap between two lines of a loop.
const LOOP_PAUSE: f64 = 0.1;
/// How much the length of a line of a loop may differ from that of its first.
const LOOP_SPREAD: f64 = 0.1;

/// The width of a line: a character of a script written without spaces takes the room of two.
fn width(text: &str) -> usize {
    text.chars().map(|c| 1 + usize::from(unspaced(c))).sum()
}

fn says_something(text: &str) -> bool {
    text.chars().any(char::is_alphanumeric)
}

/// `text` in lowercase without the punctuation around it.
fn bare(text: &str) -> String {
    text.trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase()
}

/// The period that ends `left` belongs to what it follows: a short abbreviation, a single capital,
/// dotted initials, or a number that `right` goes on.
fn holds_period(left: &str, right: &str) -> bool {
    let word = left.split_whitespace().next_back().unwrap_or("");
    let word = word.trim_start_matches(|c: char| !c.is_alphanumeric());
    let Some(word) = word.strip_suffix('.') else {
        return false;
    };
    // Only letters with a case: a Korean syllable is a word of its own.
    let initial = |part: &str| {
        let mut letters = part.chars();
        letters
            .next()
            .is_some_and(|c| c.is_lowercase() || c.is_uppercase())
            && letters.next().is_none()
    };
    let number = word.ends_with(|c: char| c.is_ascii_digit())
        && right.starts_with(|c: char| c.is_ascii_digit());
    // A small letter alone is a word: "è.", "e.".
    let initials = word.split('.').all(initial)
        && (word.contains('.') || word.chars().all(char::is_uppercase));
    number || initials || ABBREVIATIONS.contains(&word.to_lowercase().as_str())
}

/// How good a place to cut lies between `left` and `right`.
const SENTENCE: u8 = 4;
const CLAUSE: u8 = 3;
const WORD: u8 = 2;
/// Between two characters that are not known to be two words.
const CHARACTERS: u8 = 1;
/// After an abbreviation: worse than any other place.
const HELD: u8 = 0;

/// The rank of the place between `left` and `right`; `word` says a word is known to begin there.
fn rank(left: &str, right: &str, word: bool) -> u8 {
    let between = if word { WORD } else { CHARACTERS };
    let left = left
        .trim_end()
        .trim_end_matches(['"', '\'', ')', ']', '”', '’', '»', '」', '』', '）']);
    match left.chars().next_back() {
        Some('.') if holds_period(left, right) => HELD,
        // What goes on in lowercase is the same sentence.
        Some('.')
            if right
                .chars()
                .find(|c| c.is_alphanumeric())
                .is_some_and(char::is_lowercase) =>
        {
            between
        }
        Some('.' | '!' | '?' | '…' | '。' | '！' | '？' | '؟' | '۔' | '।' | '॥') => {
            SENTENCE
        }
        Some(',' | ';' | ':' | '—' | '–' | '、' | '，' | '；' | '：' | '،' | '؛') => {
            CLAUSE
        }
        _ => between,
    }
}

/// The segments that are speech. `english` says the chunk was heard as English.
fn spoken(mut heard: Vec<(Cue, &Value)>, english: bool) -> Vec<(Cue, &Value)> {
    heard.retain(|(cue, _)| says_something(&cue.text));
    let is_filler = |text: &str| FILLERS.contains(&bare(text).as_str());
    let is_sound = |text: &str| SOUNDS.contains(&bare(text).as_str());
    let other_speech = heard.iter().any(|(cue, _)| {
        !is_hallucination(&cue.text) && !is_filler(&cue.text) && !is_sound(&cue.text)
    });
    heard.retain(|(cue, _)| {
        if is_hallucination(&cue.text) {
            other_speech && english && is_plain_speech(&cue.text)
        } else if is_sound(&cue.text) {
            other_speech && cue.start >= OPENING_SECS
        } else {
            other_speech || !is_filler(&cue.text)
        }
    });
    heard
}

/// Where a line may be cut: the byte where the next piece begins.
struct Point {
    at: usize,
    /// The time of the word that begins there.
    time: Option<f64>,
    /// A word is known to begin there: a token of the server, or what follows a space.
    word: bool,
}

/// The places `text` may be cut at.
fn points(segment: &Value, text: &str) -> Vec<Point> {
    let whole = timed_tokens(segment, text).is_some();
    // When the words of the answer do not make up the text, the ones found in it still count.
    let mut found = Vec::new();
    if !whole && let Some(words) = segment.get("words").and_then(Value::as_array) {
        let mut from = 0;
        for word in words {
            let Some(said) = word.get("word").and_then(Value::as_str) else {
                continue;
            };
            if said.is_empty() || said.contains('\u{FFFD}') {
                continue;
            }
            if let Some(at) = text[from..].find(said) {
                found.push((from + at, word.get("start").and_then(Value::as_f64)));
                from += at + said.len();
            }
        }
    }
    breaks(segment, text)
        .into_iter()
        .map(|(at, time)| {
            let token = found.iter().find(|f| f.0 == at);
            let spaced = text[..at].ends_with(' ') || text[at..].starts_with(' ');
            Point {
                at,
                time: time.or_else(|| token.and_then(|f| f.1)),
                word: whole || spaced || token.is_some(),
            }
        })
        .collect()
}

/// Appends the bytes `from..to` of `text`, said from `start` to `end`, cut until each piece is
/// within the limits or has no place left to cut.
fn cut(
    text: &str,
    points: &[Point],
    (from, to): (usize, usize),
    (start, end): (f64, f64),
    limits: Phrases,
    lines: &mut Vec<Cue>,
) {
    let whole = text[from..to].trim();
    let wide = width(whole);
    let too_wide = wide > limits.max_width as usize;
    let best = |narrowest: usize| {
        points
            .iter()
            .filter(|p| p.at > from && p.at < to)
            .filter_map(|p| {
                let (left, right) = (text[from..p.at].trim(), text[p.at..to].trim());
                let rank = rank(left, right, p.word);
                // Without spaces the punctuation is the one sure place: nearer an end will do.
                let narrowest = if rank >= CLAUSE && left.chars().next_back().is_some_and(unspaced)
                {
                    narrowest.min(MIN_PIECE / 2)
                } else {
                    narrowest
                };
                let fits = |piece: &str| says_something(piece) && width(piece) >= narrowest;
                (fits(left) && fits(right))
                    .then(|| (rank, width(left).abs_diff(wide / 2), p.at, p.time))
            })
            .min_by_key(|&(rank, off, ..)| (std::cmp::Reverse(rank), off))
    };
    // Each side of a cut must last: a line with no time for two stays whole.
    let found = ((too_wide || end - start > limits.max_secs)
        && end - start >= 2.0 * MIN_PIECE_SECS)
        .then(|| best(MIN_PIECE).or_else(|| too_wide.then(|| best(1)).flatten()))
        .flatten();
    let Some((.., at, time)) = found else {
        lines.push(Cue::new(start, end, whole));
        return;
    };
    // The time of the word, when the server gives one that leaves both sides time; else the share
    // of the width, kept away from the ends.
    let (first, last) = (start + MIN_PIECE_SECS, end - MIN_PIECE_SECS);
    let middle = time
        .filter(|&t| t >= first && t <= last)
        .unwrap_or_else(|| {
            let share = width(text[from..at].trim()) as f64 / wide as f64;
            (start + (end - start) * share).max(first).min(last)
        });
    cut(text, points, (from, at), (start, middle), limits, lines);
    cut(text, points, (at, to), (middle, end), limits, lines);
}

/// `lines` with each loop as one line.
fn without_loops(lines: Vec<Cue>) -> Vec<Cue> {
    let mut out: Vec<Cue> = Vec::with_capacity(lines.len());
    let mut rest = lines.as_slice();
    while let Some(first) = rest.first() {
        let said = bare(&first.text);
        let lasting = first.end - first.start;
        let count = 1 + rest
            .windows(2)
            .take_while(|pair| {
                pair[1].start - pair[0].end <= LOOP_PAUSE
                    && (pair[1].end - pair[1].start - lasting).abs() <= LOOP_SPREAD
                    && bare(&pair[1].text) == said
            })
            .count();
        // A run too short to be a loop may still hold the start of one.
        let taken = if count >= LOOP_LINES { count } else { 1 };
        // A loop is said once, for as long as its first line: the rest of it is no speech.
        out.push(first.clone());
        rest = &rest[taken..];
    }
    out
}

/// `lines` with each fragment joined to the line before or after it, where neither is a sentence
/// that ended, no pause is between them and the two fit in one line.
fn joined(lines: Vec<Cue>, limits: Phrases) -> Vec<Cue> {
    let mut out: Vec<Cue> = Vec::with_capacity(lines.len());
    for line in lines {
        if let Some(last) = out.last_mut() {
            let fragment = |c: &Cue| c.end - c.start < FRAGMENT_SECS;
            let glued = last.text.chars().next_back().is_some_and(unspaced)
                && line.text.chars().next().is_some_and(unspaced);
            let text = format!("{}{}{}", last.text, if glued { "" } else { " " }, line.text);
            if (fragment(last) || fragment(&line))
                && rank(&last.text, &line.text, true) < SENTENCE
                && line.start - last.end <= JOIN_PAUSE
                && line.end - last.start <= limits.max_secs
                && width(&text) <= limits.max_width as usize
            {
                last.end = last.end.max(line.end);
                last.text = text;
                continue;
            }
        }
        out.push(line);
    }
    out
}

/// The lines of the segments of a chunk, each with the part of the answer it was read from.
pub(super) fn phrases(
    mut heard: Vec<(Cue, &Value)>,
    english: bool,
    limits: Phrases,
    length: f64,
) -> Vec<Cue> {
    // whisper may end a segment past the audio it was given, and what is past it is clipped off:
    // the text must be shaped within the chunk.
    heard.retain_mut(|(cue, _)| {
        cue.end = cue.end.min(length);
        cue.end - cue.start >= MIN_SHOWN_SECS
    });
    let mut lines = Vec::new();
    for (cue, segment) in spoken(heard, english) {
        let text = segment.get("text").and_then(Value::as_str);
        match text {
            Some(text) => cut(
                text,
                &points(segment, text),
                (0, text.len()),
                (cue.start, cue.end),
                limits,
                &mut lines,
            ),
            None => lines.push(cue),
        }
    }
    joined(without_loops(lines), limits)
}

#[cfg(test)]
mod tests;
