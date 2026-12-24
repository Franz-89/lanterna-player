//! The lines of a text read on its own, as a transcript is, in place of those of a subtitle: what
//! whisper invents where nobody speaks is dropped, long lines are cut at the end of a phrase,
//! fragments join the phrase they go on, and a line repeated in a loop is said once.

use serde_json::Value;

use super::wrap::{breaks, unspaced};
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

/// How good a place to cut the end of `text` is: the end of a sentence, of a clause, or of a word.
fn rank(text: &str) -> u8 {
    match text
        .trim_end()
        .trim_end_matches(['"', '\'', ')', ']', '”', '’', '»', '」', '』', '）'])
        .chars()
        .next_back()
    {
        Some('.' | '!' | '?' | '…' | '。' | '！' | '？') => 2,
        Some(',' | ';' | ':' | '—' | '–' | '、' | '，' | '；' | '：') => 1,
        _ => 0,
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

/// Where a line may be cut: the byte where the next piece begins, and the time of its first word.
type Point = (usize, Option<f64>);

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
            .filter(|&&(at, _)| at > from && at < to)
            .filter_map(|&(at, time)| {
                let (left, right) = (text[from..at].trim(), text[at..to].trim());
                let fits = |piece: &str| says_something(piece) && width(piece) >= narrowest;
                (fits(left) && fits(right))
                    .then(|| (rank(left), width(left).abs_diff(wide / 2), at, time))
            })
            .min_by_key(|&(rank, off, ..)| (std::cmp::Reverse(rank), off))
    };
    let found = (too_wide || end - start > limits.max_secs)
        .then(|| best(MIN_PIECE).or_else(|| too_wide.then(|| best(1)).flatten()))
        .flatten();
    let Some((.., at, time)) = found else {
        lines.push(Cue::new(start, end, whole));
        return;
    };
    // The time of the word, when the server gives one that can be; else the share of the width.
    let middle = time.filter(|&t| t > start && t < end).unwrap_or_else(|| {
        start + (end - start) * width(text[from..at].trim()) as f64 / wide as f64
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
        out.push(Cue::new(
            first.start,
            rest[taken - 1].end,
            first.text.clone(),
        ));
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
                && rank(&last.text) < 2
                && line.start - last.end <= JOIN_PAUSE
                && line.end - last.start <= limits.max_secs
                && width(&text) <= limits.max_width as usize
            {
                last.end = line.end;
                last.text = text;
                continue;
            }
        }
        out.push(line);
    }
    out
}

/// The lines of the segments of a chunk, each with the part of the answer it was read from.
pub(super) fn phrases(heard: Vec<(Cue, &Value)>, english: bool, limits: Phrases) -> Vec<Cue> {
    let mut lines = Vec::new();
    for (cue, segment) in spoken(heard, english) {
        let text = segment.get("text").and_then(Value::as_str);
        match text {
            Some(text) => cut(
                text,
                &breaks(segment, text),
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
