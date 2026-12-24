//! Wraps the lines the server could not. With `split_on_word` whisper.cpp ends a line only before a
//! token that starts with a space, so a script written without spaces is never cut: its lines are cut
//! here, as the server does without that field, before the token that would pass the limit. Unlike
//! the server, it keeps marks with their character and punctuation with its words.

use serde_json::Value;

use crate::speech::srt::Cue;

/// The length of a line, in characters, when the caller asks for none: the server's own default.
const DEFAULT_LINE: u32 = 60;

/// A character of a script that puts no space between words: Thai, Lao, Tibetan, Myanmar, Khmer,
/// the Japanese kana and the Chinese characters, with their punctuation. Korean puts spaces.
pub(super) fn unspaced(c: char) -> bool {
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

/// A combining mark of one of the scripts above, a variation selector or a joiner: it is part of the
/// character before it.
fn mark(c: char) -> bool {
    matches!(c,
        '\u{0300}'..='\u{036F}' | '\u{200C}' | '\u{200D}' | '\u{FE00}'..='\u{FE0F}'
            | '\u{E0100}'..='\u{E01EF}'
            // Thai and Lao.
            | '\u{0E31}' | '\u{0E33}'..='\u{0E3A}' | '\u{0E47}'..='\u{0E4E}'
            | '\u{0EB1}' | '\u{0EB3}'..='\u{0EBC}' | '\u{0EC8}'..='\u{0ECE}'
            // Tibetan.
            | '\u{0F18}' | '\u{0F19}' | '\u{0F35}' | '\u{0F37}' | '\u{0F39}' | '\u{0F3E}' | '\u{0F3F}'
            | '\u{0F71}'..='\u{0F84}' | '\u{0F86}' | '\u{0F87}' | '\u{0F8D}'..='\u{0FBC}' | '\u{0FC6}'
            // Myanmar and Khmer.
            | '\u{102B}'..='\u{103E}' | '\u{1056}'..='\u{1059}' | '\u{105E}'..='\u{1060}'
            | '\u{1062}'..='\u{1064}' | '\u{1067}'..='\u{106D}' | '\u{1071}'..='\u{1074}'
            | '\u{1082}'..='\u{108D}' | '\u{108F}' | '\u{109A}'..='\u{109D}'
            | '\u{17B4}'..='\u{17D3}' | '\u{17DD}'
            // Kana and ideographs.
            | '\u{302A}'..='\u{302F}' | '\u{3099}' | '\u{309A}' | '\u{FF9E}' | '\u{FF9F}')
}

/// What does not start a line: closing punctuation and brackets, the small kana and the marks that
/// lengthen or repeat what precedes them.
fn closes(c: char) -> bool {
    ".,!?:;)]}’”、。，．！？：；・…‥ー）］｝」』】》〉〕｡｣､･ｰ々ゝゞヽヾฯๆ".contains(c)
        || "ぁぃぅぇぉっゃゅょゎァィゥェォッャュョヮヵヶ".contains(c)
        || matches!(c, '\u{FF67}'..='\u{FF6F}')
}

/// What does not end a line: an opening bracket, a Thai or Lao vowel written before its consonant,
/// and what joins the next character to itself (the joiner, the Myanmar and Khmer stacking signs).
fn holds_next(c: char) -> bool {
    "([{‘“「『（【《〈〔［｛｢".contains(c)
        || matches!(c,
            '\u{0E40}'..='\u{0E44}' | '\u{0EC0}'..='\u{0EC4}' | '\u{200D}' | '\u{1039}' | '\u{17D2}')
}

/// A line may end between these two characters.
fn may_cut(before: char, after: char) -> bool {
    if mark(after) || closes(after) || holds_next(before) {
        return false;
    }
    before == ' ' || after == ' ' || unspaced(before) || unspaced(after)
}

/// The tokens of `segment` with their start times, when the answer gives words that make up `text`.
pub(super) fn timed_tokens<'a>(
    segment: &'a Value,
    text: &str,
) -> Option<Vec<(&'a str, Option<f64>)>> {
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
pub(super) fn breaks(segment: &Value, text: &str) -> Vec<(usize, Option<f64>)> {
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
        // Closing punctuation may pass the limit: it has nowhere else to go.
        let needed = text[at..end].trim_end_matches(closes).chars().count();
        let blank = text[from..at].trim().is_empty() || text[at..].trim().is_empty();
        if length + needed > limit && !blank {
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
