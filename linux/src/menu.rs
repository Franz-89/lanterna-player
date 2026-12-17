//! The menu as plain data (so it can be tested): the entries, their order, separators and check
//! marks. The same model feeds the context menu and the menu button of the title bar; `ui/menus.rs`
//! turns it into a `GMenu`. Mirrors `windows/src/menu.rs` minus what Linux does not have: "always
//! on top" (Wayland has no such request), Picture-in-Picture and the 360 submenu (steps of 6.B).

use crate::strings;

/// Display aspect ratios the menu offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Aspect {
    #[default]
    Auto,
    Wide16x9,
    Standard4x3,
    Cinema21x9,
    Square,
}

impl Aspect {
    pub const ALL: [Aspect; 5] = [
        Aspect::Auto,
        Aspect::Wide16x9,
        Aspect::Standard4x3,
        Aspect::Cinema21x9,
        Aspect::Square,
    ];

    /// Width / height to force, `None` for the file's own.
    pub fn ratio(self) -> Option<f64> {
        match self {
            Aspect::Auto => None,
            Aspect::Wide16x9 => Some(16.0 / 9.0),
            Aspect::Standard4x3 => Some(4.0 / 3.0),
            Aspect::Cinema21x9 => Some(21.0 / 9.0),
            Aspect::Square => Some(1.0),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Aspect::Auto => strings::ASPECT_AUTO,
            Aspect::Wide16x9 => "16:9",
            Aspect::Standard4x3 => "4:3",
            Aspect::Cinema21x9 => "21:9",
            Aspect::Square => "1:1",
        }
    }

    /// Stable name used as the target of the aspect action.
    pub fn key(self) -> &'static str {
        match self {
            Aspect::Auto => "auto",
            Aspect::Wide16x9 => "16:9",
            Aspect::Standard4x3 => "4:3",
            Aspect::Cinema21x9 => "21:9",
            Aspect::Square => "1:1",
        }
    }

    pub fn from_key(key: &str) -> Option<Aspect> {
        Aspect::ALL.into_iter().find(|a| a.key() == key)
    }
}

/// Speeds offered by the menu.
pub const SPEEDS: [f64; 6] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];

/// What choosing an entry does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    Audio(i64),
    /// `None` turns subtitles off.
    Subtitle(Option<i64>),
    LoadSubtitles,
    Speed(f64),
    Aspect(Aspect),
    OpenFile,
    OpenSettings,
    OpenAbout,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TrackItem {
    pub id: i64,
    pub label: String,
}

/// Everything the menu needs to know about the player.
#[derive(Debug, Clone, Default)]
pub struct MenuState {
    pub has_media: bool,
    pub audio: Vec<TrackItem>,
    pub audio_current: Option<i64>,
    pub subtitles: Vec<TrackItem>,
    pub subtitle_current: Option<i64>,
    pub speed: f64,
    pub aspect: Aspect,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    /// `accel` is the shortcut shown next to the label (GTK accelerator syntax); it is only a hint,
    /// the key handler of the window does the work.
    Item {
        action: Action,
        label: String,
        checked: bool,
        radio: bool,
        enabled: bool,
        accel: Option<&'static str>,
    },
    Submenu {
        label: String,
        enabled: bool,
        items: Vec<Entry>,
    },
    Separator,
}

fn radio(action: Action, label: impl Into<String>, checked: bool) -> Entry {
    Entry::Item {
        action,
        label: label.into(),
        checked,
        radio: true,
        enabled: true,
        accel: None,
    }
}

fn plain(
    action: Action,
    label: impl Into<String>,
    enabled: bool,
    accel: Option<&'static str>,
) -> Entry {
    Entry::Item {
        action,
        label: label.into(),
        checked: false,
        radio: false,
        enabled,
        accel,
    }
}

pub fn speed_label(v: f64) -> String {
    if (v - 1.0).abs() < 1e-9 {
        return strings::SPEED_NORMAL.to_string();
    }
    let mut t = format!("{v:.2}");
    while t.ends_with('0') {
        t.pop();
    }
    if t.ends_with('.') {
        t.pop();
    }
    format!("{}\u{d7}", t.replace('.', ","))
}

/// The entries of the menu for `s`, in display order.
pub fn build(s: &MenuState) -> Vec<Entry> {
    let audio: Vec<Entry> = if s.audio.is_empty() {
        vec![plain(
            Action::Audio(0),
            strings::MENU_NO_TRACKS,
            false,
            None,
        )]
    } else {
        s.audio
            .iter()
            .map(|t| {
                radio(
                    Action::Audio(t.id),
                    t.label.clone(),
                    s.audio_current == Some(t.id),
                )
            })
            .collect()
    };
    let mut subtitles = vec![radio(
        Action::Subtitle(None),
        strings::SUBTITLES_NONE,
        s.subtitle_current.is_none(),
    )];
    subtitles.extend(s.subtitles.iter().map(|t| {
        radio(
            Action::Subtitle(Some(t.id)),
            t.label.clone(),
            s.subtitle_current == Some(t.id),
        )
    }));
    subtitles.push(Entry::Separator);
    subtitles.push(plain(
        Action::LoadSubtitles,
        strings::LOAD_SUBTITLES,
        s.has_media,
        None,
    ));
    let speeds = SPEEDS
        .iter()
        .map(|v| {
            radio(
                Action::Speed(*v),
                speed_label(*v),
                (s.speed - v).abs() < 0.005,
            )
        })
        .collect();
    let aspects = Aspect::ALL
        .iter()
        .map(|a| radio(Action::Aspect(*a), a.label(), s.aspect == *a))
        .collect();
    vec![
        Entry::Submenu {
            label: strings::MENU_AUDIO.into(),
            enabled: !s.audio.is_empty(),
            items: audio,
        },
        Entry::Submenu {
            label: strings::MENU_SUBTITLES.into(),
            enabled: s.has_media,
            items: subtitles,
        },
        Entry::Submenu {
            label: strings::MENU_SPEED.into(),
            enabled: s.has_media,
            items: speeds,
        },
        Entry::Submenu {
            label: strings::MENU_ASPECT.into(),
            enabled: s.has_media,
            items: aspects,
        },
        Entry::Separator,
        plain(
            Action::OpenFile,
            strings::MENU_OPEN_FILE,
            true,
            Some("<Control>o"),
        ),
        plain(
            Action::OpenSettings,
            strings::MENU_SETTINGS,
            true,
            Some("<Control>comma"),
        ),
        plain(Action::OpenAbout, strings::MENU_ABOUT, true, None),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> MenuState {
        MenuState {
            has_media: true,
            audio: vec![
                TrackItem {
                    id: 1,
                    label: "Italiano".into(),
                },
                TrackItem {
                    id: 2,
                    label: "Inglese".into(),
                },
            ],
            audio_current: Some(2),
            subtitles: vec![TrackItem {
                id: 1,
                label: "Italiano".into(),
            }],
            subtitle_current: None,
            speed: 1.0,
            aspect: Aspect::Wide16x9,
        }
    }

    fn items(e: &Entry) -> &[Entry] {
        match e {
            Entry::Submenu { items, .. } => items,
            _ => &[],
        }
    }

    fn checked_labels(e: &Entry) -> Vec<String> {
        items(e)
            .iter()
            .filter_map(|i| match i {
                Entry::Item {
                    label,
                    checked: true,
                    ..
                } => Some(label.clone()),
                _ => None,
            })
            .collect()
    }

    fn labels(e: &Entry) -> Vec<String> {
        items(e)
            .iter()
            .filter_map(|i| match i {
                Entry::Item { label, .. } => Some(label.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn order_and_separators_follow_windows() {
        let e = build(&state());
        let shape: Vec<&str> = e
            .iter()
            .map(|e| match e {
                Entry::Submenu { label, .. } => label.as_str(),
                Entry::Separator => "-",
                Entry::Item {
                    action: Action::OpenFile,
                    ..
                } => "open",
                Entry::Item {
                    action: Action::OpenSettings,
                    ..
                } => "settings",
                Entry::Item {
                    action: Action::OpenAbout,
                    ..
                } => "about",
                _ => "?",
            })
            .collect();
        assert_eq!(
            shape,
            [
                strings::MENU_AUDIO,
                strings::MENU_SUBTITLES,
                strings::MENU_SPEED,
                strings::MENU_ASPECT,
                "-",
                "open",
                "settings",
                "about"
            ]
        );
    }

    #[test]
    fn current_choices_are_checked() {
        let entries = build(&state());
        assert_eq!(checked_labels(&entries[0]), vec!["Inglese"]);
        assert_eq!(checked_labels(&entries[1]), vec![strings::SUBTITLES_NONE]);
        assert_eq!(checked_labels(&entries[2]), vec![strings::SPEED_NORMAL]);
        assert_eq!(checked_labels(&entries[3]), vec!["16:9"]);
    }

    #[test]
    fn subtitle_track_replaces_the_off_choice() {
        let mut s = state();
        s.subtitle_current = Some(1);
        assert_eq!(checked_labels(&build(&s)[1]), vec!["Italiano"]);
    }

    #[test]
    fn speeds_and_aspects_are_the_windows_lists() {
        let e = build(&state());
        let speeds: Vec<String> = [
            "0,5\u{d7}",
            "0,75\u{d7}",
            strings::SPEED_NORMAL,
            "1,25\u{d7}",
            "1,5\u{d7}",
            "2\u{d7}",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(labels(&e[2]), speeds);
        assert_eq!(
            labels(&e[3]),
            vec![strings::ASPECT_AUTO, "16:9", "4:3", "21:9", "1:1"]
        );
    }

    #[test]
    fn subtitles_submenu_ends_with_load_after_a_separator() {
        let e = build(&state());
        let sub = items(&e[1]);
        assert!(matches!(sub[sub.len() - 2], Entry::Separator));
        assert!(matches!(
            &sub[sub.len() - 1],
            Entry::Item {
                action: Action::LoadSubtitles,
                enabled: true,
                ..
            }
        ));
    }

    #[test]
    fn menu_without_media_disables_what_needs_a_file() {
        let entries = build(&MenuState {
            speed: 1.0,
            ..MenuState::default()
        });
        for e in &entries[..4] {
            assert!(matches!(e, Entry::Submenu { enabled: false, .. }));
        }
        assert!(matches!(
            &entries[5],
            Entry::Item {
                action: Action::OpenFile,
                enabled: true,
                ..
            }
        ));
        assert!(
            matches!(
                entries.last(),
                Some(Entry::Item {
                    action: Action::OpenAbout,
                    enabled: true,
                    ..
                })
            ),
            "About is the last entry"
        );
        let audio = items(&entries[0]);
        assert!(
            matches!(&audio[0], Entry::Item { enabled: false, .. }),
            "an empty audio list shows a disabled placeholder"
        );
    }

    #[test]
    fn speed_labels_and_aspect_keys() {
        assert_eq!(speed_label(1.0), strings::SPEED_NORMAL);
        assert_eq!(speed_label(0.75), "0,75\u{d7}");
        assert_eq!(speed_label(1.5), "1,5\u{d7}");
        assert_eq!(speed_label(2.0), "2\u{d7}");
        assert_eq!(Aspect::Cinema21x9.ratio(), Some(21.0 / 9.0));
        assert_eq!(Aspect::Auto.ratio(), None);
        for a in Aspect::ALL {
            assert_eq!(Aspect::from_key(a.key()), Some(a));
        }
    }
}
