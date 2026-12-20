//! Episode recognition from file names: season and episode numbers, the series a file belongs to,
//! the label shown in playlists and the rule for "the next episode".

use std::cmp::Ordering;
use std::path::Path;

use super::playlist::natural_cmp;

/// Season and episode numbers of a file. A file that holds several episodes (`S01E01-E02`) spans
/// `first..=last`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Episode {
    /// `None` when neither the name nor the season folder says.
    pub season: Option<u32>,
    pub first: u32,
    pub last: u32,
}

impl Episode {
    /// `S01E04`, `S01E01-E02`, or `E04` without a season.
    pub fn label(&self) -> String {
        let mut out = String::new();
        if let Some(season) = self.season {
            out.push_str(&format!("S{season:02}"));
        }
        out.push_str(&format!("E{:02}", self.first));
        if self.last > self.first {
            out.push_str(&format!("-E{:02}", self.last));
        }
        out
    }
}

/// What a name says about its episode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parsed {
    pub episode: Episode,
    /// The series title in front of the episode marker, lower case and without separators or
    /// bracketed tags; empty when the name starts with the marker. Files of one series share it.
    pub series: String,
    /// The series title as written (separators turned into spaces), for display.
    pub series_title: String,
    /// The episode title after the marker, up to the first release tag (resolution, codec...).
    pub title: String,
}

/// Words that start a release tag: the title of an episode ends before the first one.
const RELEASE_TAGS: &[&str] = &[
    "480p", "576p", "720p", "1080p", "1080i", "2160p", "4k", "uhd", "hd", "web", "webrip", "webdl",
    "web-dl", "bluray", "blu-ray", "bdrip", "brrip", "dvdrip", "hdtv", "hdrip", "x264", "x265",
    "h264", "h265", "hevc", "avc", "xvid", "divx", "aac", "ac3", "eac3", "dts", "flac", "ddp5",
    "ddp2", "dd5", "10bit", "hdr", "hdr10", "remux", "proper", "repack", "multi", "dual", "amzn",
    "nf", "dsnp", "hmax", "atvp",
];

const EPISODE_WORDS: &[&str] = &[
    "episode",
    "episodio",
    "episodi",
    "épisode",
    "episódio",
    "folge",
    "ep",
    "серия",
    "серии",
];

const SEASON_WORDS: &[&str] = &[
    "season",
    "series",
    "stagione",
    "temporada",
    "saison",
    "staffel",
    "сезон",
    "시즌",
];

/// Numbers that are resolutions when written as ` - 720 `, not episodes.
const NOT_EPISODES: &[u32] = &[240, 360, 480, 576, 720];

struct Scan {
    /// The name, one character per original character, lower case.
    c: Vec<char>,
}

impl Scan {
    fn new(name: &str) -> Self {
        Self {
            c: name
                .chars()
                .map(|ch| ch.to_lowercase().next().unwrap_or(ch))
                .collect(),
        }
    }

    fn at(&self, i: usize) -> Option<char> {
        self.c.get(i).copied()
    }

    fn left_ok(&self, i: usize) -> bool {
        i == 0 || !self.c[i - 1].is_alphanumeric()
    }

    fn right_ok(&self, i: usize) -> bool {
        self.at(i).is_none_or(|ch| !ch.is_alphanumeric())
    }

    /// Reads a run of ASCII digits from `i`: its value and end; `None` when there are none or
    /// more than `max`.
    fn number(&self, i: usize, max: usize) -> Option<(u32, usize)> {
        let mut j = i;
        let mut value = 0u32;
        while let Some(d) = self.at(j).and_then(|ch| ch.to_digit(10)) {
            value = value.saturating_mul(10).saturating_add(d);
            j += 1;
        }
        (j > i && j - i <= max).then_some((value, j))
    }

    fn starts_with(&self, i: usize, word: &str) -> Option<usize> {
        let mut j = i;
        for w in word.chars() {
            if self.at(j) != Some(w) {
                return None;
            }
            j += 1;
        }
        Some(j)
    }

    fn skip_separators(&self, mut i: usize, max: usize) -> usize {
        let start = i;
        while i - start < max && self.at(i).is_some_and(|ch| " ._-#".contains(ch)) {
            i += 1;
        }
        i
    }
}

/// One marker found in a name, as character offsets.
#[derive(Debug, Clone, Copy)]
struct Marker {
    start: usize,
    end: usize,
    season: Option<u32>,
    first: u32,
    last: u32,
}

/// `S01E02`, `s1e2`, `S01E01-E02`, `S01E01E02`, `S01 E02`.
fn season_episode(s: &Scan) -> Option<Marker> {
    for i in 0..s.c.len() {
        if s.c[i] != 's' || !s.left_ok(i) {
            continue;
        }
        let Some((season, mut j)) = s.number(i + 1, 2) else {
            continue;
        };
        if s.at(j).is_some_and(|ch| " ._-".contains(ch)) {
            j += 1;
        }
        if s.at(j) != Some('e') {
            continue;
        }
        let Some((first, mut end)) = s.number(j + 1, 3) else {
            continue;
        };
        let mut last = first;
        // More episodes in the same file: `-E02`, `E02`, `-02`, `+E02`.
        loop {
            let mut k = end;
            let separated = matches!(s.at(k), Some('-' | '+'));
            if separated {
                k += 1;
            }
            let lettered = s.at(k) == Some('e');
            if lettered {
                k += 1;
            }
            if !separated && !lettered {
                break;
            }
            match s.number(k, 3) {
                // Without an `E` only a close follower counts (`S01E01-02`): `S01E01-720` and
                // `S01E01-10 Title` are a resolution and a title.
                Some((n, e)) if n > last && (lettered || (n - last <= 3 && s.right_ok(e))) => {
                    last = n;
                    end = e;
                }
                _ => break,
            }
        }
        if s.at(end).is_some_and(char::is_alphabetic) && s.at(end) != Some('v') {
            continue;
        }
        return Some(Marker {
            start: i,
            end,
            season: Some(season),
            first,
            last,
        });
    }
    None
}

/// `1x02`: the season has one or two digits, the episode two or three; resolutions such as
/// `1920x1080` and ratios such as `16x9` never match.
fn cross_notation(s: &Scan) -> Option<Marker> {
    for i in 0..s.c.len() {
        if !s.c[i].is_ascii_digit() || !s.left_ok(i) {
            continue;
        }
        let Some((season, j)) = s.number(i, 2) else {
            continue;
        };
        if s.at(j) != Some('x') {
            continue;
        }
        let Some((episode, end)) = s.number(j + 1, 3) else {
            continue;
        };
        if end - (j + 1) < 2 || !s.right_ok(end) {
            continue;
        }
        return Some(Marker {
            start: i,
            end,
            season: Some(season),
            first: episode,
            last: episode,
        });
    }
    None
}

/// A season written in words or CJK: `Season 2`, `Stagione 02`, `第2季`. Offsets and number.
fn season_words(s: &Scan) -> Option<(usize, usize, u32)> {
    for i in 0..s.c.len() {
        if !s.left_ok(i) && s.c[i] != '第' {
            continue;
        }
        for word in SEASON_WORDS {
            if let Some(j) = s.starts_with(i, word) {
                let k = s.skip_separators(j, 3);
                if let Some((n, e)) = s.number(k, 2)
                    && s.right_ok(e)
                {
                    return Some((i, e, n));
                }
            }
        }
        if s.c[i] == '第'
            && let Some((n, e)) = s.number(i + 1, 2)
            && s.at(e) == Some('季')
        {
            return Some((i, e + 1, n));
        }
    }
    None
}

/// `Episode 2`, `Episodio 02`, `Ep. 2`, `Ep2`, `第3話`, `3화`, a bare `E02`.
fn episode_words(s: &Scan) -> Option<Marker> {
    let marker = |start, end, n| Marker {
        start,
        end,
        season: None,
        first: n,
        last: n,
    };
    for i in 0..s.c.len() {
        if !s.left_ok(i) && s.c[i] != '第' {
            continue;
        }
        for word in EPISODE_WORDS {
            if let Some(j) = s.starts_with(i, word) {
                let k = s.skip_separators(j, 3);
                if let Some((n, e)) = s.number(k, 3)
                    && s.right_ok(e)
                {
                    return Some(marker(i, e, n));
                }
            }
        }
        if s.c[i] == '第'
            && let Some((n, e)) = s.number(i + 1, 3)
            && matches!(s.at(e), Some('話' | '话' | '集' | '回'))
        {
            return Some(marker(i, e + 1, n));
        }
        if s.c[i].is_ascii_digit()
            && let Some((n, e)) = s.number(i, 3)
            && s.at(e) == Some('화')
        {
            return Some(marker(i, e + 1, n));
        }
        if s.c[i] == 'e'
            && let Some((n, e)) = s.number(i + 1, 3)
            && e - (i + 1) >= 2
            && s.right_ok(e)
        {
            return Some(marker(i, e, n));
        }
    }
    None
}

/// Anime style: `Title - 02`, `Title - 02v2 [1080p]`.
fn dashed_number(s: &Scan) -> Option<Marker> {
    for i in 1..s.c.len() {
        if s.c[i] != '-' || s.c[i - 1] != ' ' || s.at(i + 1) != Some(' ') {
            continue;
        }
        // Two digits at most: `Movie - 300` is a title, not episode 300.
        let Some((n, mut e)) = s.number(i + 2, 2) else {
            continue;
        };
        if NOT_EPISODES.contains(&n) {
            continue;
        }
        if s.at(e) == Some('v')
            && let Some((_, v_end)) = s.number(e + 1, 1)
        {
            e = v_end;
        }
        if s.at(e).is_none_or(|ch| " ._[(".contains(ch)) {
            return Some(Marker {
                start: i - 1,
                end: e,
                season: None,
                first: n,
                last: n,
            });
        }
    }
    None
}

/// The season a folder name says: `Season 2`, `S02`, `Stagione 02`, `第2季`; `Specials` is 0.
pub fn season_of_folder(name: &str) -> Option<u32> {
    let s = Scan::new(name);
    if let Some((_, _, n)) = season_words(&s) {
        return Some(n);
    }
    let text: String = s.c.iter().collect();
    let text = text.trim();
    if text == "specials" {
        return Some(0);
    }
    let digits = text.strip_prefix('s')?;
    if digits.is_empty() || digits.len() > 2 || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// Removes `[..]` and `(..)` groups.
fn without_brackets(text: &str) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    for ch in text.chars() {
        match ch {
            '[' | '(' => depth += 1,
            ']' | ')' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out
}

fn words(text: &str) -> Vec<String> {
    without_brackets(text)
        .split(|c: char| c == '.' || c == '_' || c.is_whitespace())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

fn is_dash(word: &str) -> bool {
    word.chars().all(|c| c == '-' || c == '–')
}

fn series_title(before: &str) -> String {
    let mut ws = words(before);
    ws.retain(|w| !is_dash(w));
    ws.join(" ")
}

fn episode_title(after: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for w in words(after) {
        if RELEASE_TAGS.contains(&w.to_lowercase().as_str()) {
            break;
        }
        if out.is_empty() && is_dash(&w) {
            continue;
        }
        out.push(w);
    }
    while out.last().is_some_and(|w| is_dash(w)) {
        out.pop();
    }
    out.join(" ")
}

fn strip_extension(name: &str) -> &str {
    match name.rfind('.') {
        Some(dot) if dot > 0 && name.len() - dot <= 6 && !name[dot + 1..].contains(' ') => {
            &name[..dot]
        }
        _ => name,
    }
}

/// Reads the episode of a file name (with or without its extension). `None` for names that carry
/// no episode marker, including years (`2024`), resolutions (`1080p`, `1920x1080`) and codecs
/// (`x264`).
pub fn parse_name(name: &str) -> Option<Parsed> {
    let stem = strip_extension(name);
    let s = Scan::new(stem);
    let mut season_span = None;
    let marker = match season_episode(&s).or_else(|| cross_notation(&s)) {
        Some(m) => m,
        None => {
            let m = episode_words(&s).or_else(|| dashed_number(&s))?;
            season_span = season_words(&s).filter(|(a, b, _)| *b <= m.start || *a >= m.end);
            Marker {
                season: season_span.map(|(_, _, n)| n),
                ..m
            }
        }
    };
    let chars: Vec<char> = stem.chars().collect();
    let slice = |a: usize, b: usize| -> String {
        chars[a.min(chars.len())..b.min(chars.len())]
            .iter()
            .collect()
    };
    let (before, after) = match season_span {
        Some((a, b, _)) if b <= marker.start => (slice(0, a), slice(marker.end, chars.len())),
        Some((a, b, _)) => (
            slice(0, marker.start),
            slice(marker.end, a) + &slice(b, chars.len()),
        ),
        None => (slice(0, marker.start), slice(marker.end, chars.len())),
    };
    let title = series_title(&before);
    Some(Parsed {
        episode: Episode {
            season: marker.season,
            first: marker.first,
            last: marker.last,
        },
        series: title.to_lowercase(),
        series_title: title,
        title: episode_title(&after),
    })
}

/// Like [`parse_name`] for a path; a file whose name has no season takes the season of its folder
/// (`Show/Season 2/Episode 05.mkv`).
pub fn parse_path(path: &Path) -> Option<Parsed> {
    let name = path.file_name()?.to_string_lossy();
    let mut parsed = parse_name(&name)?;
    if parsed.episode.season.is_none() {
        parsed.episode.season = path
            .parent()
            .and_then(Path::file_name)
            .and_then(|folder| season_of_folder(&folder.to_string_lossy()));
    }
    Some(parsed)
}

/// The playlist row text of a file that is an episode: `S01E04 · Cancer Man`. Without a title
/// after the marker the series title stands in; `None` for files that are not episodes.
pub fn playlist_label(path: &Path) -> Option<String> {
    let parsed = parse_path(path)?;
    let label = parsed.episode.label();
    let text = if parsed.title.is_empty() {
        parsed.series_title
    } else {
        parsed.title
    };
    Some(if text.is_empty() {
        label
    } else {
        format!("{label} · {text}")
    })
}

/// Whether `next` is the episode that follows `current` in the same series: the next number of the
/// same season, or the first of the following season.
pub fn is_next_episode(current: &Parsed, next: &Parsed) -> bool {
    if current.series != next.series {
        return false;
    }
    let (a, b) = (current.episode, next.episode);
    match (a.season, b.season) {
        (x, y) if x == y => b.first == a.last + 1,
        (Some(x), Some(y)) => y == x + 1 && b.first <= 1,
        _ => false,
    }
}

/// Whether the file `next` is the episode that follows the file `current`.
pub fn follows(current: &Path, next: &Path) -> bool {
    match (parse_path(current), parse_path(next)) {
        (Some(a), Some(b)) => is_next_episode(&a, &b),
        _ => false,
    }
}

/// Order of two episodes: by series, season, episode, then by natural name order.
pub fn episode_cmp(a: (&Parsed, &str), b: (&Parsed, &str)) -> Ordering {
    natural_cmp(&a.0.series, &b.0.series)
        .then_with(|| {
            a.0.episode
                .season
                .unwrap_or(0)
                .cmp(&b.0.episode.season.unwrap_or(0))
        })
        .then_with(|| a.0.episode.first.cmp(&b.0.episode.first))
        .then_with(|| natural_cmp(a.1, b.1))
}

#[cfg(test)]
mod tests;
