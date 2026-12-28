//! Sentences cut over several lines. Subtitles cut a sentence where the line is full, not where the
//! sense ends. A translation model given the pieces as separate lines joins them again: it answers
//! with the whole sentence at one number and fills the other numbers with repeats, or completes a
//! lone piece with the text around it. So the sentences are found here, to be translated whole, and
//! their translation is shared out over the lines they were on.

use std::ops::Range;

use super::cache::starts_in;
use super::srt::Cue;

/// The most lines a sentence may be on. What is longer is not a sentence but lines without
/// punctuation, which mean something each on its own.
pub const MAX_LINES: usize = 6;
/// A longer pause than this between two lines ends the sentence, seconds.
pub const MAX_PAUSE: f64 = 2.0;
/// Lines that are on screen together for longer than this are not one after the other, seconds.
const MAX_OVERLAP: f64 = 0.5;
/// A sentence must end in one line in this many before a line that does not is taken as a piece of one.
const LINES_PER_ENDING: usize = 4;

/// How much a cut after the end of a sentence, or after a comma, may miss the place where the
/// original is cut to be chosen all the same (share of the average length of a line).
const SENTENCE_PULL: f64 = 0.3;
const COMMA_PULL: f64 = 0.15;

const TITLES: &[&str] = &["Mr.", "Mrs.", "Ms.", "Dr.", "St.", "Prof."];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ending {
    /// The sentence is over.
    Full,
    /// Over, unless the next line goes on with a small letter.
    Soft,
    Open,
}

fn is_full_stop(c: char) -> bool {
    matches!(c, '.' | '。' | '．' | '｡' | '۔' | '।' | '॥' | '։' | '።')
}

fn is_sentence_end(c: char) -> bool {
    is_full_stop(c) || matches!(c, '!' | '?' | '！' | '？' | '؟' | '‼' | '⁇' | '⁈' | '⁉')
}

fn is_comma(c: char) -> bool {
    matches!(
        c,
        ',' | ';' | ':' | '，' | '、' | '；' | '：' | '،' | '؛' | '…'
    )
}

fn is_closer(c: char) -> bool {
    matches!(
        c,
        '"' | '\'' | '”' | '’' | '»' | '›' | ')' | ']' | '」' | '』' | '）' | '】' | '》'
    )
}

/// Chinese characters and Japanese kana, written without spaces.
fn is_unspaced(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}')
}

fn is_hiragana(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{309f}')
}

fn body(text: &str) -> &str {
    text.trim_end_matches(|c: char| c.is_whitespace() || is_closer(c))
}

/// A full stop that belongs to a title, not to the sentence.
fn is_title(text: &str) -> bool {
    let word = text
        .rsplit(|c: char| !(c.is_alphanumeric() || c == '.'))
        .next();
    word.is_some_and(|w| TITLES.contains(&w))
}

fn ending(text: &str) -> Ending {
    let body = body(text);
    if is_title(body) {
        return Ending::Open;
    }
    if body.ends_with("..") || body.ends_with(['…', ':', '：', ';', '-', '–', '—']) {
        Ending::Soft
    } else if body.ends_with(is_sentence_end) {
        Ending::Full
    } else {
        Ending::Open
    }
}

/// Where the sentences of `text` end (bytes, closing quotes included). A small letter after the full
/// stop means that it was not one.
fn sentence_ends(text: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if !(is_sentence_end(c) || c == '…') {
            continue;
        }
        while chars
            .next_if(|&(_, n)| is_sentence_end(n) || is_closer(n) || n == '…')
            .is_some()
        {}
        let end = chars.peek().map_or(text.len(), |&(next, _)| next);
        let apart = chars
            .peek()
            .is_none_or(|&(_, n)| n.is_whitespace() || is_unspaced(n));
        if apart && !starts_small(&text[end..]) && !is_title(&text[..at + c.len_utf8()]) {
            out.push(end);
        }
    }
    out
}

/// Dialogue, sounds, songs and formatted text: never a piece of the sentence around it.
fn stands_alone(text: &str) -> bool {
    text.contains(['<', '>', '{', '}', '♪', '♫'])
        || text.lines().any(|l| {
            l.trim_start()
                .starts_with(['-', '–', '—', '[', '(', '（', '【', '#'])
        })
}

fn starts_small(text: &str) -> bool {
    text.chars()
        .find(|c| c.is_alphanumeric())
        .is_some_and(char::is_lowercase)
}

/// How a text writes its sentences.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sentences {
    /// Sentences end with a full stop. Without them (common in Chinese subtitles) a line that ends
    /// with nothing says nothing, and every line stays on its own.
    punctuated: bool,
}

/// What is translated as one text: a sentence, or a line on its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sentence {
    pub text: String,
    /// The lines it is on.
    pub lines: Range<usize>,
    /// How many of its characters are on each of them.
    shares: Vec<usize>,
}

impl Sentence {
    /// It is all there is on its line.
    fn is_line(&self, cues: &[Cue]) -> bool {
        self.lines.len() == 1 && self.text == cues[self.lines.start].text
    }
}

impl Sentences {
    /// The more of the text is given, the surer the reading.
    pub fn read(cues: &[Cue]) -> Self {
        let ends = |c: &&Cue| !sentence_ends(&c.text).is_empty();
        Self {
            punctuated: cues.iter().filter(ends).count() * LINES_PER_ENDING >= cues.len()
                && cues.iter().any(|c| {
                    let ends = sentence_ends(&c.text);
                    ends.iter()
                        .any(|&at| body(&c.text[..at]).ends_with(is_full_stop))
                }),
        }
    }

    /// The last sentence of `cue` goes on in `next`.
    fn runs_on(&self, cue: &Cue, next: &Cue) -> bool {
        self.punctuated
            && (-MAX_OVERLAP..=MAX_PAUSE).contains(&(next.start - cue.end))
            && !stands_alone(&cue.text)
            && !stands_alone(&next.text)
            && match ending(&cue.text) {
                Ending::Full => false,
                Ending::Soft => starts_small(&next.text),
                Ending::Open => true,
            }
    }

    /// The text as sentences. A line that shares no sentence with its neighbours is not divided.
    pub fn split(&self, cues: &[Cue]) -> Vec<Sentence> {
        let mut out = Vec::new();
        let mut from = 0;
        for i in 0..cues.len() {
            if i + 1 < cues.len() && self.runs_on(&cues[i], &cues[i + 1]) {
                continue;
            }
            if from == i {
                out.push(Sentence {
                    text: cues[i].text.clone(),
                    lines: i..i + 1,
                    shares: vec![1],
                });
            } else {
                split_run(&cues[from..=i], from, &mut out);
            }
            from = i + 1;
        }
        out
    }

    /// The lines with a sentence that is still open where the `covered` text ends, as stretches: the
    /// rest of it is in text that has not been generated yet.
    pub fn unfinished(
        &self,
        cues: &[Cue],
        covered: &[(f64, f64)],
        duration: f64,
    ) -> Vec<(f64, f64)> {
        covered
            .iter()
            .filter(|&&(_, edge)| self.punctuated && edge < duration)
            .filter_map(|&(from, edge)| {
                let last = cues
                    .iter()
                    .rposition(|c| starts_in(c.start, (from, edge)))?;
                let line = &cues[last];
                if edge - line.end > MAX_PAUSE
                    || stands_alone(&line.text)
                    || ending(&line.text) != Ending::Open
                {
                    return None;
                }
                let near = last.saturating_sub(MAX_LINES)..last + 1;
                let first = self.split(&cues[near.clone()]).last()?.lines.start + near.start;
                // Too long already to be read as one sentence, whatever comes.
                (last - first + 1 < MAX_LINES).then(|| (cues[first].start.max(from), edge))
            })
            .collect()
    }
}

/// The sentences of lines that run on into each other; `first` is the number of the first line.
fn split_run(cues: &[Cue], first: usize, out: &mut Vec<Sentence>) {
    let rows: Vec<String> = cues.iter().map(|c| one_row(&c.text)).collect();
    let text = rows.join(" ");
    // Where each line ends in the text, the space after it included.
    let borders: Vec<usize> = rows
        .iter()
        .scan(0, |at, row| {
            *at += row.len() + 1;
            Some(*at)
        })
        .collect();
    let line_of = |byte: usize| borders.partition_point(|&b| b <= byte);
    let mut push = |from: usize, to: usize| {
        let lines = line_of(from)..line_of(to - 1) + 1;
        let shares = lines
            .clone()
            .map(|l| {
                let start = if l == 0 { 0 } else { borders[l - 1] };
                let part = from.max(start)..to.min(borders[l]);
                text[part].trim_end().chars().count()
            })
            .collect();
        out.push(Sentence {
            text: text[from..to].trim().to_string(),
            lines: lines.start + first..lines.end + first,
            shares,
        });
    };
    let mut from = 0;
    let mut ends = sentence_ends(&text);
    if ends.last() != Some(&text.len()) {
        ends.push(text.len());
    }
    for to in ends {
        let start = from + (text[from..].len() - text[from..].trim_start().len());
        from = to;
        if start >= to {
            continue;
        }
        let lines = line_of(start)..line_of(to - 1) + 1;
        if lines.len() <= MAX_LINES {
            push(start, to);
            continue;
        }
        // Not one sentence but lines without punctuation (a song, a list): each on its own.
        let mut at = start;
        for line in lines {
            let end = borders[line].min(to);
            push(at, end);
            at = end;
        }
    }
}

/// The lines of `cues` that `sentences` are on, each with its translation: `answers` shared out in
/// the proportions of the original. A line that was on two rows gets two. A line has `None` when
/// there is not a word for every line that runs on into it.
pub fn share_out(
    cues: &[Cue],
    sentences: &[Sentence],
    answers: &[String],
) -> Vec<(usize, Option<String>)> {
    let mut out = Vec::new();
    let mut from = 0;
    for to in 1..=sentences.len() {
        // Sentences that share a line are put back together.
        if to < sentences.len() && sentences[to].lines.start < sentences[to - 1].lines.end {
            continue;
        }
        let (run, given) = (&sentences[from..to], &answers[from..to]);
        from = to;
        let lines = run[0].lines.start..run[run.len() - 1].lines.end;
        if let ([one], [answer]) = (run, given)
            && one.is_line(cues)
        {
            out.push((lines.start, Some(answer.clone())));
            continue;
        }
        let (text, wanted) = put_together(run, given);
        match cut(&text, &wanted) {
            Some(pieces) => out.extend(
                lines
                    .zip(pieces)
                    .map(|(l, piece)| (l, Some(in_rows(piece, &cues[l].text)))),
            ),
            None => out.extend(lines.map(|l| (l, None))),
        }
    }
    out
}

/// The answers as one text, and where in it the original goes to a new line (characters).
fn put_together(sentences: &[Sentence], answers: &[String]) -> (String, Vec<f64>) {
    let mut text = String::new();
    let mut wanted = Vec::new();
    for (sentence, answer) in sentences.iter().zip(answers) {
        // No space after the full stop of a script that writes none.
        if text.chars().last().is_some_and(|c| c < '\u{3000}') {
            text.push(' ');
        }
        let answer = one_row(answer);
        let before = text.chars().count() as f64;
        let length = answer.chars().count() as f64;
        let all: usize = sentence.shares.iter().sum();
        let mut share = 0;
        for part in &sentence.shares[..sentence.shares.len() - 1] {
            share += part;
            wanted.push(before + length * share as f64 / all.max(1) as f64);
        }
        text.push_str(&answer);
    }
    (text, wanted)
}

fn in_rows(text: String, original: &str) -> String {
    if original.lines().count() < 2 {
        return text;
    }
    let middle = text.chars().count() as f64 / 2.0;
    cut(&text, &[middle]).map_or(text, |rows| rows.join("\n"))
}

fn one_row(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Cuts `text` near every place in `wanted` (characters), preferring the punctuation there. `None`
/// when there are fewer words than pieces.
fn cut(text: &str, wanted: &[f64]) -> Option<Vec<String>> {
    // Every place where the text may be cut: the byte, the characters before it, and how much the
    // punctuation there attracts the cut.
    let mut places: Vec<(usize, f64, f64)> = Vec::new();
    let japanese = text.contains(is_hiragana);
    let mut chars = text.char_indices().enumerate().peekable();
    let mut before = ' ';
    while let Some((n, (_, c))) = chars.next() {
        let Some(&(_, (at, next))) = chars.peek() else {
            break;
        };
        let last = if c.is_whitespace() { before } else { c };
        before = last;
        let glued = next.is_whitespace()
            || is_closer(next)
            || is_comma(next)
            || is_sentence_end(next)
            || matches!(next, 'ー' | '々');
        // A Japanese word seldom begins with hiragana, its endings are written in it.
        let word_begins = !japanese || (is_hiragana(c) && !is_hiragana(next));
        let here = c.is_whitespace()
            || (is_unspaced(c) && word_begins)
            || (is_unspaced(next) && (is_comma(c) || is_sentence_end(c)));
        if here && !(glued && !c.is_whitespace()) {
            let pull = if is_sentence_end(last) {
                SENTENCE_PULL
            } else if is_comma(last) {
                COMMA_PULL
            } else {
                0.0
            };
            places.push((at, (n + 1) as f64, pull));
        }
    }
    let line = text.chars().count() as f64 / (wanted.len() + 1) as f64;
    let mut pieces = Vec::with_capacity(wanted.len() + 1);
    let (mut from, mut used) = (0, 0);
    for (i, wanted_at) in wanted.iter().enumerate() {
        // The cuts still to come need a place each.
        let to_come = wanted.len() - 1 - i;
        let free = used..places.len().checked_sub(to_come)?.max(used);
        let cost = |&(_, at, pull): &(usize, f64, f64)| (at - wanted_at).abs() - pull * line;
        let best = free.min_by(|&a, &b| cost(&places[a]).total_cmp(&cost(&places[b])))?;
        pieces.push(text[from..places[best].0].trim().to_string());
        from = places[best].0;
        used = best + 1;
    }
    pieces.push(text[from..].trim().to_string());
    pieces.iter().all(|p| !p.is_empty()).then_some(pieces)
}

#[cfg(test)]
mod tests;
