//! The menu as plain data (so it can be tested): the entries, their order, separators and check
//! marks. The same model feeds the context menu and the menu button of the title bar; `ui/menus.rs`
//! turns it into a `GMenu`. Mirrors `windows/src/menu.rs` minus what Linux does not have: "always
//! on top" (Wayland has no such request; the window menu of GNOME has it, and the app says so when
//! Picture-in-Picture starts).

use lanterna_core::{ProjectionOverride, StereoLayout};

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
            Aspect::Auto => strings::aspect_auto(),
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
    /// The 360 mode of the current file: `None` follows the file's metadata.
    Projection(Option<ProjectionOverride>),
    ResetView,
    OpenFile,
    OpenSettings,
    OpenAbout,
    TogglePip,
    /// Saves the current frame (Video submenu).
    Screenshot,
    /// Start casting to the TV with this id.
    CastTo(u64),
    CastStop,
    CastSearch,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TrackItem {
    pub id: i64,
    pub label: String,
}

/// A TV in the cast list.
#[derive(Debug, Clone, PartialEq)]
pub struct CastDeviceItem {
    pub id: u64,
    pub name: String,
    /// Shown after the name; empty when the model adds nothing.
    pub model: String,
}

/// What the cast list needs to know.
#[derive(Debug, Clone, Default)]
pub struct CastMenu {
    pub devices: Vec<CastDeviceItem>,
    /// The window is a remote control for a TV.
    pub casting: bool,
    pub searching: bool,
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
    /// The manual 360 choice for the current file (`None`: automatic).
    pub projection: Option<ProjectionOverride>,
    /// The video is being shown as a sphere.
    pub is_360: bool,
    /// The compact Picture-in-Picture window is on: no panels there.
    pub pip: bool,
    /// The open file is audio: no aspect ratio, 360 view or Picture-in-Picture.
    pub audio_file: bool,
    pub cast: CastMenu,
}

/// The choices of the 360 submenu, in display order, with the key the menu action carries.
pub fn projection_choices() -> [(Option<ProjectionOverride>, &'static str, &'static str); 4] {
    let mono = StereoLayout::Mono;
    [
        (None, "auto", strings::projection_auto()),
        (
            Some(ProjectionOverride::Equirectangular { stereo: mono }),
            "on",
            strings::projection_on(),
        ),
        (
            Some(ProjectionOverride::Equirectangular180 { stereo: mono }),
            "on180",
            strings::projection_on_180(),
        ),
        (
            Some(ProjectionOverride::Flat),
            "off",
            strings::projection_off(),
        ),
    ]
}

/// The menu key of a 360 choice.
pub fn projection_key(choice: Option<ProjectionOverride>) -> &'static str {
    projection_choices()
        .into_iter()
        .find(|(c, _, _)| *c == choice)
        .map_or("auto", |(_, key, _)| key)
}

/// The 360 choice of a menu key.
pub fn projection_from_key(key: &str) -> Option<Option<ProjectionOverride>> {
    projection_choices()
        .into_iter()
        .find(|(_, k, _)| *k == key)
        .map(|(c, _, _)| c)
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

/// The entries of the cast list: the TVs (or a stop entry while casting), then the search.
pub fn build_cast(c: &CastMenu) -> Vec<Entry> {
    let mut entries = Vec::new();
    if c.casting {
        entries.push(plain(
            Action::CastStop,
            strings::text(strings::Key::MenuCastStop),
            true,
            None,
        ));
    } else if c.devices.is_empty() {
        entries.push(plain(
            Action::CastSearch,
            strings::text(strings::Key::MenuCastNone),
            false,
            None,
        ));
    } else {
        for d in &c.devices {
            let label = if d.model.is_empty() {
                d.name.clone()
            } else {
                format!("{} \u{b7} {}", d.name, d.model)
            };
            entries.push(plain(Action::CastTo(d.id), label, true, None));
        }
    }
    entries.push(Entry::Separator);
    if c.searching {
        entries.push(plain(
            Action::CastSearch,
            strings::text(strings::Key::MenuCastSearching),
            false,
            None,
        ));
    } else {
        entries.push(plain(
            Action::CastSearch,
            strings::text(strings::Key::MenuCastSearch),
            true,
            None,
        ));
    }
    entries
}

/// The entries of the menu for `s`, in display order.
pub fn build(s: &MenuState) -> Vec<Entry> {
    let audio: Vec<Entry> = if s.audio.is_empty() {
        vec![plain(
            Action::Audio(0),
            strings::menu_no_tracks(),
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
        strings::subtitles_none(),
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
        strings::load_subtitles(),
        s.has_media,
        None,
    ));
    let speeds = SPEEDS
        .iter()
        .map(|v| {
            radio(
                Action::Speed(*v),
                strings::speed_label(*v),
                (s.speed - v).abs() < 0.005,
            )
        })
        .collect();
    let aspects = Aspect::ALL
        .iter()
        .map(|a| radio(Action::Aspect(*a), a.label(), s.aspect == *a))
        .collect();
    let mut spherical: Vec<Entry> = projection_choices()
        .into_iter()
        .map(|(choice, _, label)| radio(Action::Projection(choice), label, s.projection == choice))
        .collect();
    spherical.push(Entry::Separator);
    spherical.push(plain(
        Action::ResetView,
        strings::reset_view(),
        s.is_360,
        Some("r"),
    ));
    let video = s.has_media && !s.audio_file;
    let playback = vec![Entry::Submenu {
        label: strings::menu_speed().into(),
        enabled: s.has_media,
        items: speeds,
    }];
    let video_items = vec![
        Entry::Submenu {
            label: strings::menu_aspect().into(),
            enabled: video,
            items: aspects,
        },
        Entry::Submenu {
            label: strings::menu_360().into(),
            enabled: video,
            items: spherical,
        },
        Entry::Separator,
        plain(
            Action::Screenshot,
            strings::text(strings::Key::MenuScreenshot),
            video,
            Some("<Control>s"),
        ),
    ];
    vec![
        Entry::Submenu {
            label: strings::menu_audio().into(),
            enabled: !s.audio.is_empty(),
            items: audio,
        },
        Entry::Submenu {
            label: strings::menu_subtitles().into(),
            enabled: s.has_media,
            items: subtitles,
        },
        Entry::Submenu {
            label: strings::menu_playback().into(),
            enabled: s.has_media,
            items: playback,
        },
        Entry::Submenu {
            label: strings::menu_video().into(),
            enabled: video,
            items: video_items,
        },
        Entry::Separator,
        plain(
            Action::TogglePip,
            strings::picture_in_picture(),
            video,
            Some("i"),
        ),
        Entry::Submenu {
            label: strings::text(strings::Key::MenuCast).into(),
            enabled: s.has_media,
            items: build_cast(&s.cast),
        },
        Entry::Separator,
        plain(
            Action::OpenFile,
            strings::menu_open_file(),
            true,
            Some("<Control>o"),
        ),
        plain(
            Action::OpenSettings,
            strings::menu_settings(),
            !s.pip,
            Some("<Control>comma"),
        ),
        plain(Action::OpenAbout, strings::menu_about(), !s.pip, None),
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
            projection: None,
            is_360: false,
            pip: false,
            audio_file: false,
            cast: CastMenu::default(),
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
                Entry::Item {
                    action: Action::TogglePip,
                    ..
                } => "pip",
                _ => "?",
            })
            .collect();
        assert_eq!(
            shape,
            [
                strings::menu_audio(),
                strings::menu_subtitles(),
                strings::menu_playback(),
                strings::menu_video(),
                "-",
                "pip",
                strings::text(strings::Key::MenuCast),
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
        assert_eq!(checked_labels(&entries[1]), vec![strings::subtitles_none()]);
        assert_eq!(
            checked_labels(&items(&entries[2])[0]),
            vec![strings::speed_normal()]
        );
        assert_eq!(checked_labels(&items(&entries[3])[0]), vec!["16:9"]);
    }

    #[test]
    fn an_audio_file_has_no_aspect_360_or_picture_in_picture() {
        let disabled = |e: &Entry| match e {
            Entry::Submenu { enabled, .. } | Entry::Item { enabled, .. } => !enabled,
            Entry::Separator => false,
        };
        let mut s = state();
        let video = build(&s);
        s.audio_file = true;
        let audio = build(&s);
        let titles = [strings::menu_video(), strings::picture_in_picture()];
        let named = |entries: &[Entry]| -> Vec<bool> {
            entries
                .iter()
                .filter(|e| match e {
                    Entry::Submenu { label, .. } => titles.contains(&label.as_str()),
                    Entry::Item {
                        action: Action::TogglePip,
                        ..
                    } => true,
                    _ => false,
                })
                .map(disabled)
                .collect()
        };
        assert_eq!(named(&video), vec![false; 2]);
        assert_eq!(named(&audio), vec![true; 2]);
    }

    #[test]
    fn the_360_submenu_checks_the_current_choice_and_resets_only_when_active() {
        let mut s = state();
        let e = build(&s);
        let sphere = &items(&e[3])[1];
        assert_eq!(
            labels(sphere),
            vec![
                strings::projection_auto(),
                strings::projection_on(),
                strings::projection_on_180(),
                strings::projection_off(),
                strings::reset_view(),
            ]
        );
        assert_eq!(checked_labels(sphere), vec![strings::projection_auto()]);
        let reset = |e: &Entry| {
            matches!(
                items(e).last(),
                Some(Entry::Item {
                    action: Action::ResetView,
                    enabled: true,
                    accel: Some("r"),
                    ..
                })
            )
        };
        assert!(!reset(sphere), "reset is disabled while the video is flat");
        s.projection = Some(ProjectionOverride::Flat);
        assert_eq!(
            checked_labels(&items(&build(&s)[3])[1]),
            vec![strings::projection_off()]
        );
        s.projection = Some(ProjectionOverride::Equirectangular180 {
            stereo: StereoLayout::Mono,
        });
        assert_eq!(
            checked_labels(&items(&build(&s)[3])[1]),
            vec![strings::projection_on_180()]
        );
        s.is_360 = true;
        assert!(reset(&items(&build(&s)[3])[1]));
    }

    #[test]
    fn projection_keys_round_trip() {
        for (choice, key, _) in projection_choices() {
            assert_eq!(projection_key(choice), key);
            assert_eq!(projection_from_key(key), Some(choice));
        }
        assert_eq!(projection_from_key("nope"), None);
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
            strings::speed_normal(),
            "1,25\u{d7}",
            "1,5\u{d7}",
            "2\u{d7}",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(labels(&items(&e[2])[0]), speeds);
        assert_eq!(
            labels(&items(&e[3])[0]),
            vec![strings::aspect_auto(), "16:9", "4:3", "21:9", "1:1"]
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
    fn pip_entry_is_after_the_submenus_and_panels_are_off_in_pip() {
        let entries = build(&state());
        assert!(matches!(
            &entries[5],
            Entry::Item {
                action: Action::TogglePip,
                enabled: true,
                accel: Some("i"),
                ..
            }
        ));
        let entries = build(&MenuState {
            pip: true,
            ..state()
        });
        for action in [Action::OpenSettings, Action::OpenAbout] {
            assert!(entries.iter().any(|e| matches!(
                e,
                Entry::Item { action: a, enabled: false, .. } if *a == action
            )));
        }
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
                action: Action::TogglePip,
                enabled: false,
                ..
            }
        ));
        assert!(
            matches!(&entries[6], Entry::Submenu { enabled: false, .. }),
            "the cast list needs a file"
        );
        assert!(matches!(
            &entries[8],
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

    fn cast_menu(devices: &[(u64, &str, &str)]) -> CastMenu {
        CastMenu {
            devices: devices
                .iter()
                .map(|(id, name, model)| CastDeviceItem {
                    id: *id,
                    name: (*name).into(),
                    model: (*model).into(),
                })
                .collect(),
            ..CastMenu::default()
        }
    }

    #[test]
    fn the_cast_list_shows_tvs_with_their_model_then_the_search() {
        let entries = build_cast(&cast_menu(&[
            (7, "Salotto", "OLED55C31LA"),
            (9, "Camera", ""),
        ]));
        assert_eq!(entries.len(), 4);
        let Entry::Item {
            action: Action::CastTo(7),
            label,
            enabled: true,
            ..
        } = &entries[0]
        else {
            panic!("{:?}", entries[0])
        };
        assert_eq!(label, "Salotto \u{b7} OLED55C31LA");
        assert!(
            matches!(&entries[1], Entry::Item { action: Action::CastTo(9), label, .. } if label == "Camera")
        );
        assert_eq!(entries[2], Entry::Separator);
        assert!(matches!(
            &entries[3],
            Entry::Item {
                action: Action::CastSearch,
                enabled: true,
                ..
            }
        ));
    }

    #[test]
    fn the_cast_list_says_when_nothing_was_found_or_it_is_searching() {
        let mut c = cast_menu(&[]);
        let entries = build_cast(&c);
        assert!(
            matches!(&entries[0], Entry::Item { enabled: false, label, .. } if label == strings::text(strings::Key::MenuCastNone))
        );
        c.searching = true;
        assert!(
            matches!(build_cast(&c).last(), Some(Entry::Item { action: Action::CastSearch, enabled: false, label, .. }) if label == strings::text(strings::Key::MenuCastSearching))
        );
    }

    #[test]
    fn while_casting_the_list_offers_to_stop() {
        let mut c = cast_menu(&[(1, "TV", "")]);
        c.casting = true;
        let entries = build_cast(&c);
        assert!(matches!(
            &entries[0],
            Entry::Item {
                action: Action::CastStop,
                enabled: true,
                ..
            }
        ));
        assert!(!entries.iter().any(|e| matches!(
            e,
            Entry::Item {
                action: Action::CastTo(_),
                ..
            }
        )));
    }

    #[test]
    fn the_context_menu_has_the_cast_list_after_picture_in_picture() {
        let mut s = state();
        s.cast = cast_menu(&[(1, "TV", "")]);
        let entries = build(&s);
        assert!(matches!(
            &entries[5],
            Entry::Item {
                action: Action::TogglePip,
                ..
            }
        ));
        let Entry::Submenu {
            enabled: true,
            items,
            ..
        } = &entries[6]
        else {
            panic!("{:?}", entries[6])
        };
        assert!(matches!(
            &items[0],
            Entry::Item {
                action: Action::CastTo(1),
                ..
            }
        ));
    }

    #[test]
    fn the_video_submenu_holds_aspect_360_and_the_screenshot() {
        let e = build(&state());
        let video = items(&e[3]);
        assert_eq!(video.len(), 4);
        assert!(
            matches!(&video[0], Entry::Submenu { label, .. } if label == strings::menu_aspect())
        );
        assert!(matches!(&video[1], Entry::Submenu { label, .. } if label == strings::menu_360()));
        assert!(matches!(video[2], Entry::Separator));
        assert!(matches!(
            &video[3],
            Entry::Item {
                action: Action::Screenshot,
                enabled: true,
                accel: Some("<Control>s"),
                ..
            }
        ));
        let playback = items(&e[2]);
        assert_eq!(playback.len(), 1);
        assert!(
            matches!(&playback[0], Entry::Submenu { label, .. } if label == strings::menu_speed())
        );
        let audio = build(&MenuState {
            audio_file: true,
            ..state()
        });
        assert!(matches!(&audio[3], Entry::Submenu { enabled: false, .. }));
        assert!(matches!(&audio[2], Entry::Submenu { enabled: true, .. }));
    }

    #[test]
    fn speed_labels_and_aspect_keys() {
        assert_eq!(strings::speed_label(1.0), strings::speed_normal());
        assert_eq!(strings::speed_label(0.75), "0,75\u{d7}");
        assert_eq!(strings::speed_label(1.5), "1,5\u{d7}");
        assert_eq!(strings::speed_label(2.0), "2\u{d7}");
        assert_eq!(Aspect::Cinema21x9.ratio(), Some(21.0 / 9.0));
        assert_eq!(Aspect::Auto.ratio(), None);
        for a in Aspect::ALL {
            assert_eq!(Aspect::from_key(a.key()), Some(a));
        }
    }
}
