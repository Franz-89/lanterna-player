//! Wraps the lines the server could not. With `split_on_word` whisper.cpp ends a line only before a
//! token that starts with a space, so a script written without spaces is never cut: its lines are cut
//! here, as the server does without that field, before the token that would pass the limit.

use serde_json::Value;

use crate::speech::srt::Cue;

/// The length of a line, in characters, when the caller asks for none: the server's own default.
const DEFAULT_LINE: u32 = 60;

/// A character of a script that puts no space between words: Thai, Lao, Tibetan, Myanmar, Khmer,
/// the Japanese kana and the Chinese characters, with their punctuation. Korean puts spaces.
fn unspaced(c: char) -> bool {
    matches!(c,
        '\u{0E00}'..='\u{0FFF}'
            | '\u{1000}'..='\u{109F}'
            | '\u{1780}'..='\u{17FF}'
            | '\u{3000}'..='\u{30FF}'
            | '\u{31F0}'..='\u{31FF}'
            | '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{FF00}'..='\u{FF9F}'
            | '\u{20000}'..='\u{3FFFF}')
}

/// A line may end between these two characters.
fn may_cut(before: char, after: char) -> bool {
    before == ' ' || after == ' ' || unspaced(before) || unspaced(after)
}

/// The tokens of `segment` with their start times, when the answer gives words that make up `text`.
fn timed_tokens<'a>(segment: &'a Value, text: &str) -> Option<Vec<(&'a str, Option<f64>)>> {
    let tokens: Vec<(&str, Option<f64>)> = segment
        .get("words")?
        .as_array()?
        .iter()
        .map(|w| {
            Some((
                w.get("word")?.as_str()?,
                w.get("start").and_then(Value::as_f64),
            ))
        })
        .collect::<Option<_>>()?;
    let joined: String = tokens.iter().map(|(word, _)| *word).collect();
    (joined == text).then_some(tokens)
}

/// Where `text` may be cut, as byte offsets with the time of the token that starts there: at the
/// start of a token, or of a character when the tokens are not known. The first is 0.
fn breaks(segment: &Value, text: &str) -> Vec<(usize, Option<f64>)> {
    let tokens = timed_tokens(segment, text).unwrap_or_else(|| {
        text.char_indices()
            .map(|(at, c)| (&text[at..at + c.len_utf8()], None))
            .collect()
    });
    let mut found = Vec::new();
    let mut at = 0;
    for (token, time) in tokens {
        let around = text[..at]
            .chars()
            .next_back()
            .zip(text[at..].chars().next());
        if around.is_none_or(|(before, after)| may_cut(before, after)) {
            found.push((at, time));
        }
        at += token.len();
    }
    found
}

/// `cue` as lines of at most `max_line` characters when it is longer and holds a script written
/// without spaces; else as it is. `segment` is the part of the answer it was read from.
/// The times of the cuts are those of the tokens, or else follow the share of the characters.
pub(super) fn wrap(cue: Cue, segment: &Value, max_line: Option<u32>) -> Vec<Cue> {
    let limit = max_line.unwrap_or(DEFAULT_LINE) as usize;
    let text = segment.get("text").and_then(Value::as_str).unwrap_or("");
    if cue.text.chars().count() <= limit || !text.chars().any(unspaced) {
        return vec![cue];
    }
    let points = breaks(segment, text);
    let ends = points.iter().skip(1).map(|p| p.0).chain([text.len()]);
    let mut cuts = Vec::new();
    let (mut from, mut length) = (0, 0);
    for (&(at, time), end) in points.iter().zip(ends) {
        let next = text[at..end].chars().count();
        let blank = text[from..at].trim().is_empty() || text[at..].trim().is_empty();
        if length + next > limit && !blank {
            cuts.push((at, time));
            (from, length) = (at, 0);
        }
        length += next;
    }
    let mut last = cue.start;
    let in_order = cuts.iter().all(|&(_, time)| {
        time.is_some_and(|t| {
            let after = t > last && t < cue.end;
            last = t;
            after
        })
    });
    let all = text.chars().count() as f64;
    let share =
        |at: usize| cue.start + (cue.end - cue.start) * text[..at].chars().count() as f64 / all;
    let mut lines = Vec::new();
    let (mut from, mut start) = (0, cue.start);
    for (at, time) in cuts.into_iter().chain([(text.len(), Some(cue.end))]) {
        let end = match time {
            _ if at == text.len() => cue.end,
            Some(t) if in_order => t,
            _ => share(at),
        };
        lines.push(Cue::new(start, end, text[from..at].trim()));
        (from, start) = (at, end);
    }
    lines
}
