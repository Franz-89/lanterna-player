//! Reading the keyboard table: the command of a key, the lines of the shortcuts panel, and the key named by
//! a menu or a tooltip.

use super::keys::CAP_TEXTS;
use super::{Chord, Command, Key, Mods, Platform, ROWS, Row, Situation, Texts, Topic};
use crate::common::messages::shortcut_spoken;
use crate::media::profile::{KeyScope, MediaProfile};
use crate::model3d::ModelLayers;

/// The modifiers a row must have for `held`, best first. Shift is optional: with it, the rows of Shift win
/// (Shift+Left steps a frame) and the others follow (Shift+K is still K). On Windows and Linux Alt hides
/// Ctrl, because AltGr is Ctrl+Alt there and types characters.
fn passes(held: Mods, platform: Platform) -> [Mods; 2] {
    let mut wanted = held;
    if platform != Platform::MacOs {
        wanted.control = false;
        if held.alt {
            wanted.primary = false;
        }
    }
    [
        wanted,
        Mods {
            shift: false,
            ..wanted
        },
    ]
}

/// The command the window runs for a key press in the media mode `scope`. `focus_active` is true while a
/// control has the keyboard focus. The keys the menu bar of the Mac takes are not among them.
pub fn command_for_key(
    platform: Platform,
    key: Key,
    held: Mods,
    focus_active: bool,
    scope: KeyScope,
) -> Option<Command> {
    passes(held, platform).iter().find_map(|mods| {
        ROWS.iter()
            .find(|row| {
                row.chord == Chord { mods: *mods, key }
                    && row.is_for_window(platform)
                    && row.when.holds(focus_active)
                    && row.scope.matches(scope)
            })
            .map(|row| row.command)
    })
}

/// The first row of `command` on `platform` that acts in `scope` and that `fits`: one made for the scope
/// before one for every scope.
fn row_of(
    platform: Platform,
    command: Command,
    scope: KeyScope,
    fits: impl Fn(&Row) -> bool,
) -> Option<&'static Row> {
    let find = |in_scope: &dyn Fn(&Row) -> bool| {
        ROWS.iter().find(|row| {
            row.command == command && row.platforms.has(platform) && in_scope(row) && fits(row)
        })
    };
    find(&|row| row.scope == scope).or_else(|| find(&|row| row.scope.matches(scope)))
}

/// The key in the tooltip of a button that does what `command` does: a plain letter when it has one, in lower
/// case, else its first key.
pub fn tooltip_key(
    platform: Platform,
    command: Command,
    scope: KeyScope,
    text: Texts,
) -> Option<String> {
    let plain_letter = |row: &Row| {
        row.chord.mods == Mods::default()
            && matches!(row.chord.key, Key::Char(c) if c.is_ascii_alphabetic())
    };
    let row = if matches!(scope, KeyScope::Image | KeyScope::Model) {
        // The keys made for pictures and for models come first, whatever they are.
        row_of(platform, command, scope, |row| {
            row.scope == scope && plain_letter(row)
        })
        .or_else(|| row_of(platform, command, scope, |row| row.scope == scope))
    } else {
        None
    }
    .or_else(|| row_of(platform, command, scope, plain_letter))
    .or_else(|| row_of(platform, command, scope, |_| true))?;
    let label = row.chord.label(platform, text);
    let bare = row.chord.mods == Mods::default() && label.chars().count() == 1;
    Some(if bare { label.to_lowercase() } else { label })
}

/// The first key of `command` on `platform` in the mode `scope`, whoever acts on it.
pub fn chord_of(platform: Platform, command: Command, scope: KeyScope) -> Option<Chord> {
    row_of(platform, command, scope, |_| true).map(|row| row.chord)
}

/// The key equivalent the menu bar of the Mac gives to the item that does what `command` does.
pub fn menu_bar_chord(command: Command) -> Option<Chord> {
    ROWS.iter()
        .find(|row| row.command == command && row.is_for_menu_bar())
        .map(|row| row.chord)
}

/// A line of the shortcuts panel: the key caps of every row that does the same thing, and what they do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutEntry {
    /// Each alternative is one chord: `["Ctrl", "O"]`.
    pub alternatives: Vec<Vec<String>>,
    pub description: String,
    /// "Ctrl+O: Open file", for assistive technology.
    pub spoken: String,
}

/// A topic of the shortcuts panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutGroup {
    pub title: String,
    pub entries: Vec<ShortcutEntry>,
}

/// The shortcuts panel of `platform`: the listed rows by topic, in display order. Rows of a topic that do the
/// same thing (same text) share one line: "Space / K". While a 3D model is open (`model_open`) only the keys that do
/// something to it are listed, and its own ones only then.
pub fn shortcut_groups(platform: Platform, text: Texts, model_open: bool) -> Vec<ShortcutGroup> {
    Topic::ALL
        .iter()
        .map(|topic| ShortcutGroup {
            title: text(topic.title_id()).to_string(),
            entries: entries_of(*topic, platform, text, model_open),
        })
        .filter(|group| !group.entries.is_empty())
        .collect()
}

/// The heading `row` is under in the panel; `None` when what is open has no use for it.
fn topic_in_panel(row: &Row, model_open: bool) -> Option<Topic> {
    if !row.scope.listed(model_open) {
        return None;
    }
    if !model_open {
        return Some(row.topic);
    }
    let model = Situation {
        has_media: true,
        profile: MediaProfile::MODEL,
        model_layers: ModelLayers::ALL,
        ..Situation::default()
    };
    row.command.resolve(&model)?;
    // The keys that turn the 360 view turn a model.
    Some(match row.topic {
        Topic::View360 => Topic::Models,
        topic => topic,
    })
}

fn entries_of(
    topic: Topic,
    platform: Platform,
    text: Texts,
    model_open: bool,
) -> Vec<ShortcutEntry> {
    let mut lines: Vec<(&'static str, Vec<Chord>)> = Vec::new();
    let rows = ROWS
        .iter()
        .filter(|row| row.listed && row.platforms.has(platform))
        .filter(|row| topic_in_panel(row, model_open) == Some(topic));
    for row in rows {
        match lines.iter_mut().find(|(id, _)| *id == row.text) {
            Some((_, chords)) => chords.push(row.chord),
            None => lines.push((row.text, vec![row.chord])),
        }
    }
    lines
        .into_iter()
        .map(|(id, chords)| {
            let description = text(id).to_string();
            let caps = |spoken| {
                chords
                    .iter()
                    .map(move |chord| chord.caps(platform, spoken, text))
            };
            let spoken: Vec<String> = caps(true).map(|caps| caps.join("+")).collect();
            ShortcutEntry {
                alternatives: caps(false).collect(),
                spoken: shortcut_spoken(
                    &|word| text(word.id()),
                    &spoken.join(text("shortcuts_spoken_or")),
                    &description,
                ),
                description,
            }
        })
        .collect()
}

/// The names of every text the functions of this module ask for on `platform`: what an app whose catalog
/// lives outside Rust hands over.
pub fn text_ids(platform: Platform) -> Vec<&'static str> {
    let mut ids: Vec<&'static str> = ["shortcuts_spoken", "shortcuts_spoken_or"]
        .into_iter()
        .chain(CAP_TEXTS.iter().copied())
        .chain(Topic::ALL.iter().map(|topic| topic.title_id()))
        .chain(
            ROWS.iter()
                .filter(|row| row.platforms.has(platform))
                .map(|row| row.text),
        )
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}
