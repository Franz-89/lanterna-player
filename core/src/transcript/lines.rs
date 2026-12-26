//! The phrases of a transcript, each with its translation, and the text to copy or save.

use crate::speech::srt::{self, Cue};

/// How far apart two times may be and still be the same: the resolution of an SRT timestamp,
/// with room for the error of its binary form.
const SAME_TIME: f64 = 0.001 + 1e-9;

/// How long before its start a phrase already counts as the one at the position, in seconds. A seek in an
/// audio file may stop at the start of a packet, a little before the time that was asked for (seen with
/// libmpv 0.41): a click on a line while paused would then mark the line before it.
const EARLY: f64 = 0.1;

/// One phrase: times in seconds.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub start: f64,
    pub end: f64,
    pub text: String,
    pub translation: Option<String>,
}

/// The phrases of `original`, each with the one of `translated` that has its start and its end.
/// Both are ordered by start. A translation that is empty or the same as its original is none:
/// what could not be translated is saved as it was heard.
pub fn join(original: &[Cue], translated: &[Cue]) -> Vec<Line> {
    let same = |a: f64, b: f64| (a - b).abs() <= SAME_TIME;
    let mut taken = vec![false; translated.len()];
    // The first translated phrase that does not start before the original at hand.
    let mut first = 0;
    original
        .iter()
        .map(|cue| {
            while translated
                .get(first)
                .is_some_and(|t| t.start < cue.start - SAME_TIME)
            {
                first += 1;
            }
            let found = (first..translated.len())
                .take_while(|&i| same(translated[i].start, cue.start))
                .find(|&i| !taken[i] && same(translated[i].end, cue.end));
            let translation = found.and_then(|i| {
                taken[i] = true;
                let text = translated[i].text.trim();
                (!text.is_empty() && text != cue.text.trim()).then(|| translated[i].text.clone())
            });
            Line {
                start: cue.start,
                end: cue.end,
                text: cue.text.clone(),
                translation,
            }
        })
        .collect()
}

/// The phrase at `position`: the last one that has started or is about to (`EARLY`), also in the silence
/// after it; `None` before the first. `lines` are ordered by start.
pub fn line_at(lines: &[Line], position: f64) -> Option<usize> {
    lines
        .partition_point(|line| line.start - EARLY <= position)
        .checked_sub(1)
}

/// `text` on one line: a break inside a phrase would split it in what is written.
fn one_line(text: &str) -> String {
    let parts: Vec<&str> = text
        .split(['\n', '\r'])
        .filter(|part| !part.trim().is_empty())
        .collect();
    parts.join(" ")
}

/// The phrase and, when `translations` is true and it has one, its translation on the next line.
/// An empty one of the two is left out: an empty line would end the phrase early.
fn written(line: &Line, translations: bool) -> String {
    let translation = line.translation.as_deref().filter(|_| translations);
    let parts: Vec<String> = [Some(line.text.as_str()), translation]
        .into_iter()
        .flatten()
        .map(one_line)
        .filter(|part| !part.is_empty())
        .collect();
    parts.join("\n")
}

/// The text without times, one phrase per line. With `translations` each is followed by its
/// translation, and an empty line separates the phrases.
pub fn to_txt(lines: &[Line], translations: bool) -> String {
    let between = if translations { "\n\n" } else { "\n" };
    let phrases: Vec<String> = lines
        .iter()
        .map(|line| written(line, translations))
        .collect();
    let mut text = phrases.join(between);
    if !text.is_empty() {
        text.push('\n');
    }
    text
}

/// The phrases as SRT; with `translations` the translation is a second line of its phrase.
pub fn to_srt(lines: &[Line], translations: bool) -> String {
    let cues: Vec<Cue> = lines
        .iter()
        .map(|line| Cue::new(line.start, line.end, written(line, translations)))
        .collect();
    srt::write(&cues)
}

#[cfg(test)]
mod tests;
