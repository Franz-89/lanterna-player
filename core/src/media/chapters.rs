//! Chapters that mean an intro, a recap, the credits or a preview of the next episode, and the
//! time ranges a player can offer to skip.

use crate::engine::player::Chapter;

mod nav;
pub use nav::{index_at, playing_at, shown_title, step_target};

/// What a chapter of an episode holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChapterKind {
    /// Opening titles or theme.
    Intro,
    /// "Previously on...".
    Recap,
    /// Closing titles.
    Credits,
    /// The teaser of the next episode.
    Preview,
}

impl ChapterKind {
    /// Credits and preview belong to the end of the video; intro and recap to the start.
    pub fn is_end(self) -> bool {
        matches!(self, Self::Credits | Self::Preview)
    }
}

/// A chapter range that can be skipped: playing from `start` up to `end` (seconds).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkipSegment {
    pub kind: ChapterKind,
    pub start: f64,
    pub end: f64,
}

/// Longest range offered for skipping, by kind. A chapter longer than this is more likely a
/// mislabelled film chapter than an intro.
fn longest(kind: ChapterKind) -> f64 {
    match kind {
        ChapterKind::Credits => 1200.0,
        _ => 600.0,
    }
}

const INTRO: &[&str] = &[
    "intro",
    "opening",
    "opening credits",
    "opening titles",
    "opening theme",
    "opening sequence",
    "op",
    "ncop",
    "title sequence",
    "main title",
    "main titles",
    "theme song",
    "sigla",
    "sigla iniziale",
    "sigla di apertura",
    "apertura",
    "titoli di testa",
    "generique",
    "generique de debut",
    "generique d ouverture",
    "cabecera",
    "vorspann",
    "abertura",
    "tema de abertura",
    "заставка",
    "опенинг",
    "вступительные титры",
    "オープニング",
    "オープニングテーマ",
    "片头",
    "片頭",
    "片头曲",
    "오프닝",
    "인트로",
    "오프닝 크레딧",
];

const RECAP: &[&str] = &[
    "recap",
    "recap of previous episode",
    "previously",
    "riassunto",
    "riepilogo",
    "nelle puntate precedenti",
    "puntate precedenti",
    "resume",
    "resume des episodes precedents",
    "precedemment",
    "resumen",
    "resumen anterior",
    "previamente",
    "anteriormente",
    "en capitulos anteriores",
    "capitulos anteriores",
    "resumo",
    "nos episodios anteriores",
    "episodios anteriores",
    "zusammenfassung",
    "was bisher geschah",
    "ruckblick",
    "ранее",
    "ранее в сериале",
    "предыдущие серии",
    "в предыдущих сериях",
    "краткое содержание",
    "рекап",
    "前情提要",
    "前情回顾",
    "前情回顧",
    "前情",
    "あらすじ",
    "前回のあらすじ",
    "前回まで",
    "リキャップ",
    "이전 줄거리",
    "지난 줄거리",
    "리캡",
];

/// Recap titles that go on with the name of the series ("Previously on Show").
const RECAP_PREFIXES: &[&str] = &[
    "previously on",
    "last time on",
    "precedemment dans",
    "anteriormente en",
    "nelle puntate precedenti",
    "ранее в",
];

const CREDITS: &[&str] = &[
    "credits",
    "end credits",
    "ending credits",
    "closing credits",
    "end titles",
    "closing titles",
    "ending",
    "ed",
    "nced",
    "outro",
    "titoli di coda",
    "sigla finale",
    "sigla di chiusura",
    "chiusura",
    "generique de fin",
    "generique fin",
    "creditos",
    "creditos finales",
    "creditos finais",
    "encerramento",
    "tema de encerramento",
    "abspann",
    "nachspann",
    "endcredits",
    "титры",
    "конечные титры",
    "финальные титры",
    "эндинг",
    "片尾",
    "片尾曲",
    "片尾字幕",
    "演职员表",
    "职员表",
    "エンディング",
    "エンディングテーマ",
    "スタッフロール",
    "クレジット",
    "엔딩",
    "엔딩 크레딧",
    "크레딧",
];

const PREVIEW: &[&str] = &[
    "preview",
    "previews",
    "episode preview",
    "next episode preview",
    "next time",
    "next time on",
    "next on",
    "coming next",
    "coming up",
    "next episode",
    "pv",
    "anteprima",
    "anteprima prossimo episodio",
    "prossimamente",
    "prossima puntata",
    "prochainement",
    "episode suivant",
    "apercu",
    "prochain episode",
    "avance",
    "proximamente",
    "proximo capitulo",
    "avance del proximo capitulo",
    "adelanto",
    "proximo episodio",
    "previa",
    "no proximo episodio",
    "vorschau",
    "nachste folge",
    "in der nachsten folge",
    "превью",
    "в следующей серии",
    "анонс",
    "следующая серия",
    "下集预告",
    "下集預告",
    "预告",
    "下期预告",
    "下回预告",
    "次回予告",
    "予告",
    "예고",
    "다음 회 예고",
    "다음 화 예고",
    "다음 예고",
];

/// Words that decorate a title without changing its meaning.
const FILLER: &[&str] = &[
    "part",
    "no",
    "nr",
    "number",
    "parte",
    "teil",
    "partie",
    "часть",
    "creditless",
    "clean",
    "textless",
    "version",
];

/// Lower case, full-width digits folded, accents removed, anything but letters and digits turned
/// into a space, letters and digits split apart (`op2` → `op 2`), numbers and filler words dropped.
fn normalize(title: &str) -> String {
    let mut spaced = String::new();
    let mut last_digit: Option<bool> = None;
    for ch in title.chars().flat_map(char::to_lowercase) {
        let ch = match ch {
            '０'..='９' => {
                char::from_u32(u32::from('0') + (u32::from(ch) - u32::from('０'))).unwrap_or(ch)
            }
            _ => ch,
        };
        let folded: &str = match ch {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => "a",
            'ç' => "c",
            'è' | 'é' | 'ê' | 'ë' => "e",
            'ì' | 'í' | 'î' | 'ï' => "i",
            'ñ' => "n",
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' => "o",
            'ù' | 'ú' | 'û' | 'ü' => "u",
            'ß' => "ss",
            'ё' => "е",
            _ => "",
        };
        if !folded.is_empty() {
            spaced.push_str(folded);
            last_digit = Some(false);
        } else if ch.is_alphanumeric() {
            let digit = ch.is_ascii_digit();
            if last_digit.is_some_and(|d| d != digit) {
                spaced.push(' ');
            }
            spaced.push(ch);
            last_digit = Some(digit);
        } else {
            spaced.push(' ');
            last_digit = None;
        }
    }
    let kept: Vec<&str> = spaced
        .split_whitespace()
        .filter(|w| !w.chars().all(|c| c.is_ascii_digit()) && !FILLER.contains(w))
        .collect();
    kept.join(" ")
}

/// Numbered generic chapter words in the ten app languages (after [`normalize`]).
const GENERIC_TITLES: &[&str] = &[
    "chapter",
    "capitolo",
    "chapitre",
    "kapitel",
    "capitulo",
    "глава",
    "章节",
    "章",
    "第 章",
    "チャプター",
    "챕터",
    "제 장",
    "장",
];

/// True when `title` carries no meaningful chapter name: empty, a pure timestamp or number, or a
/// generic numbered label (such as `"Chapter 01"` or `"Capitolo 3"`) in any of the app's
/// languages. Reuses the same normalisation as [`classify_title`].
pub fn is_generic_title(title: &str) -> bool {
    let text = normalize(title);
    text.is_empty() || GENERIC_TITLES.contains(&text.as_str())
}

/// The kind of chapter a title names, in any of the app's languages; `None` for every other
/// title (`Chapter 01`, `Capitolo 01`, a release name, `Introduction to physics`).
pub fn classify_title(title: &str) -> Option<ChapterKind> {
    let text = normalize(title);
    if text.is_empty() {
        return None;
    }
    let listed = |list: &[&str]| list.iter().any(|p| normalize(p) == text);
    if listed(RECAP)
        || RECAP_PREFIXES.iter().any(|p| {
            let p = normalize(p);
            text == p || text.starts_with(&format!("{p} "))
        })
    {
        Some(ChapterKind::Recap)
    } else if listed(INTRO) {
        Some(ChapterKind::Intro)
    } else if listed(CREDITS) {
        Some(ChapterKind::Credits)
    } else if listed(PREVIEW) {
        Some(ChapterKind::Preview)
    } else {
        None
    }
}

/// The skippable ranges of a file: each chapter whose title is of a known kind, up to the start of
/// the next chapter (or the end of the file). Ranges that are empty or too long for their kind are
/// left out. `duration` 0 means unknown: the last chapter then has no end and is left out.
pub fn skip_segments(chapters: &[Chapter], duration: f64) -> Vec<SkipSegment> {
    let mut out = Vec::new();
    for (i, chapter) in chapters.iter().enumerate() {
        let Some(kind) = classify_title(&chapter.title) else {
            continue;
        };
        let end = match chapters.get(i + 1) {
            Some(next) => next.start,
            None if duration > 0.0 => duration,
            None => continue,
        };
        let length = end - chapter.start;
        if chapter.start.is_finite() && length >= 1.0 && length <= longest(kind) {
            out.push(SkipSegment {
                kind,
                start: chapter.start,
                end,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests;
