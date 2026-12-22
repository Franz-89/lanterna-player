//! What each page of the panel lists: the summaries of the root rows and the entries of every subpage.

use super::*;
use lanterna_core::media::profile::BarSet;

/// What the open file allows.
pub(super) fn gear_capabilities(s: &MenuState) -> CommandCapabilities {
    capabilities(&CommandContext {
        has_media: s.has_media,
        profile: s.profile,
        is_360: s.is_360,
        loading: s.loading,
        pip: s.pip,
        playlist_count: s.playlist_count,
    })
}

/// The file allows subtitles.
pub(super) fn can_subtitles(s: &MenuState) -> bool {
    gear_capabilities(s).subtitles
}

/// The name of the 360 mode the file is shown in.
pub(super) fn projection_summary(s: &MenuState) -> String {
    menus::projection_choices()
        .into_iter()
        .find(|(choice, _, _)| *choice == s.projection)
        .map_or_else(
            || i18n::projection_auto().to_owned(),
            |(_, _, label)| label.to_owned(),
        )
}

/// The rows of the 360 page: the modes, and the way back to the first view while it is a sphere.
pub(super) fn view360_entries(s: &MenuState) -> Vec<GearItem> {
    let mut items: Vec<GearItem> = menus::projection_choices()
        .into_iter()
        .map(|(choice, _, label)| GearItem {
            label: label.to_owned(),
            enabled: true,
            kind: ItemKind::Action {
                action: GearAction::Projection(choice),
                radio: true,
                checked: s.projection == choice,
            },
        })
        .collect();
    if s.is_360 {
        items.push(GearItem {
            label: String::new(),
            enabled: false,
            kind: ItemKind::Divider,
        });
        items.push(GearItem {
            label: i18n::reset_view().to_owned(),
            enabled: true,
            kind: ItemKind::Action {
                action: GearAction::ResetView,
                radio: false,
                checked: false,
            },
        });
    }
    items
}

pub(super) fn subtitle_summary(s: &MenuState) -> String {
    s.subtitle_current
        .or(s.secondary.current)
        .and_then(|id| s.subtitles.iter().find(|t| t.id == id))
        .map(|t| t.label.clone())
        .unwrap_or_else(|| i18n::subtitles_none().to_string())
}

pub(super) fn secondary_summary(s: &MenuState) -> String {
    s.secondary
        .current
        .and_then(|id| s.subtitles.iter().find(|t| t.id == id))
        .map(|t| t.label.clone())
        .unwrap_or_else(|| i18n::subtitles_none().to_string())
}

pub(super) fn audio_summary(s: &MenuState) -> String {
    s.audio_current
        .and_then(|id| s.audio.iter().find(|t| t.id == id))
        .map(|t| t.label.clone())
        .unwrap_or_default()
}

/// What the timer is set to, for the row of the root page.
pub(super) fn sleep_summary(sleep: &crate::menus::SleepMenu) -> String {
    match sleep.setting {
        SleepSetting::Minutes(m) => i18n::text_with(
            Key::SleepMinutes,
            &[("minutes", &sleep.minutes_left.unwrap_or(m).to_string())],
        ),
        setting => crate::series::sleep::setting_label(setting),
    }
}

pub(super) fn chapter_summary(s: &GearState) -> String {
    s.chapter_current
        .and_then(|idx| s.chapters.iter().find(|(i, _, _)| *i == idx))
        .map(|(i, title, _)| menus::chapter_label(*i, title))
        .unwrap_or_default()
}

pub(super) fn chapter_entries(s: &GearState) -> Vec<GearItem> {
    let Some(load) = s.load else {
        return Vec::new();
    };
    s.chapters
        .iter()
        .map(|(index, title, _)| GearItem {
            label: menus::chapter_label(*index, title),
            enabled: !s.casting,
            kind: ItemKind::Action {
                action: GearAction::Chapter {
                    load,
                    index: *index,
                },
                radio: true,
                checked: s.chapter_current == Some(*index),
            },
        })
        .collect()
}

pub(super) fn items_from_entries(entries: Vec<Entry>) -> Vec<GearItem> {
    entries
        .into_iter()
        .filter_map(|e| match e {
            Entry::Separator => Some(GearItem {
                label: String::new(),
                enabled: false,
                kind: ItemKind::Divider,
            }),
            Entry::Item {
                action,
                label,
                checked,
                radio,
                enabled,
                ..
            } => {
                let action = match action {
                    Action::Speed(v) => GearAction::Speed(v),
                    Action::Audio(id) => GearAction::Audio(id),
                    Action::Subtitle(id) => GearAction::Subtitle(id),
                    Action::LoadSubtitles => GearAction::LoadSubtitles,
                    Action::SecondarySubtitle(id) => GearAction::SecondarySubtitle(id),
                    Action::ShowOriginalSubtitle(id) => GearAction::ShowOriginal(id),
                    Action::SleepSetting(setting) => GearAction::SleepSetting(setting),
                    Action::SleepAction(action) => GearAction::SleepAction(action),
                    Action::Rotate(degrees) => GearAction::Rotate(degrees),
                    Action::SlideshowInterval(secs) => GearAction::SlideshowInterval(secs),
                    _ => return None,
                };
                Some(GearItem {
                    label,
                    enabled,
                    kind: ItemKind::Action {
                        action,
                        radio,
                        checked,
                    },
                })
            }
            Entry::Submenu { .. } => None,
        })
        .collect()
}

/// The title and the rows of a page.
pub(super) fn build_view(view: GearView, g: &GearState) -> (Option<String>, Vec<GearItem>) {
    let s = &g.menu;
    let subtitles = can_subtitles(s);
    match view {
        GearView::Root => match s.profile.bar {
            BarSet::Picture => {
                let can = gear_capabilities(s);
                let mut items = vec![GearItem {
                    label: i18n::text(Key::MenuRotate).to_string(),
                    enabled: can.rotate,
                    kind: ItemKind::Subpanel {
                        target: GearView::Rotate,
                        icon: Some(Icon::RotateRight),
                        value: format!("{}\u{b0}", s.rotation),
                    },
                }];
                if s.profile.view360 {
                    items.push(GearItem {
                        label: i18n::menu_360().to_string(),
                        enabled: can.view360,
                        kind: ItemKind::Subpanel {
                            target: GearView::View360,
                            icon: Some(Icon::View360),
                            value: projection_summary(s),
                        },
                    });
                }
                items.push(GearItem {
                    label: i18n::text(Key::SettingSlideshowInterval).to_string(),
                    enabled: true,
                    kind: ItemKind::Subpanel {
                        target: GearView::SlideshowInterval,
                        icon: Some(Icon::Timer),
                        value: i18n::seek_step(s.slideshow_interval_secs),
                    },
                });
                (None, items)
            }
            // A model has no gear panel (`gear` is off in its profile).
            BarSet::Model => (None, Vec::new()),
            BarSet::Timeline | BarSet::Compact => {
                let mut items = vec![
                    GearItem {
                        label: i18n::menu_speed().to_string(),
                        enabled: s.has_media && s.profile.speed,
                        kind: ItemKind::Subpanel {
                            target: GearView::Speed,
                            icon: Some(Icon::Speed),
                            value: i18n::speed_label(s.speed),
                        },
                    },
                    GearItem {
                        label: i18n::menu_subtitles().to_string(),
                        enabled: subtitles,
                        kind: ItemKind::Subpanel {
                            target: GearView::Subtitles,
                            icon: Some(Icon::ClosedCaption),
                            value: subtitle_summary(s),
                        },
                    },
                ];
                if s.audio.len() > 1 {
                    items.push(GearItem {
                        label: i18n::menu_audio().to_string(),
                        enabled: true,
                        kind: ItemKind::Subpanel {
                            target: GearView::Audio,
                            icon: Some(Icon::GraphicEq),
                            value: audio_summary(s),
                        },
                    });
                }
                if !g.chapters.is_empty() && g.load.is_some() {
                    items.push(GearItem {
                        label: i18n::text(Key::AccChapters).to_string(),
                        enabled: !g.casting,
                        kind: ItemKind::Subpanel {
                            target: GearView::Chapters,
                            icon: Some(Icon::FormatListBulleted),
                            value: chapter_summary(g),
                        },
                    });
                }
                items.push(GearItem {
                    label: i18n::text(Key::MenuSleepTimer).to_string(),
                    enabled: true,
                    kind: ItemKind::Subpanel {
                        target: GearView::Sleep,
                        icon: Some(Icon::Bedtime),
                        value: sleep_summary(&s.sleep),
                    },
                });
                (None, items)
            }
        },
        GearView::Rotate => (
            Some(i18n::text(Key::MenuRotate).to_string()),
            items_from_entries(menus::rotation_entries(s, gear_capabilities(s).rotate)),
        ),
        GearView::View360 => (Some(i18n::menu_360().to_string()), view360_entries(s)),
        GearView::SlideshowInterval => (
            Some(i18n::text(Key::SettingSlideshowInterval).to_string()),
            items_from_entries(menus::slideshow_interval_entries(s.slideshow_interval_secs)),
        ),
        GearView::Sleep => (
            Some(i18n::text(Key::MenuSleepTimer).to_string()),
            items_from_entries(menus::sleep_entries(&s.sleep)),
        ),
        GearView::Speed => (
            Some(i18n::menu_speed().to_string()),
            items_from_entries(menus::speed_entries(s)),
        ),
        GearView::Subtitles => {
            let mut items = items_from_entries(menus::subtitle_track_entries(s, subtitles));
            items.push(GearItem {
                label: String::new(),
                enabled: false,
                kind: ItemKind::Divider,
            });
            items.push(GearItem {
                label: i18n::load_subtitles().to_string(),
                enabled: subtitles,
                kind: ItemKind::Action {
                    action: GearAction::LoadSubtitles,
                    radio: false,
                    checked: false,
                },
            });
            items.push(GearItem {
                label: i18n::text(Key::SecondSubtitle).to_string(),
                enabled: menus::has_secondary_subtitles(s, subtitles),
                kind: ItemKind::Subpanel {
                    target: GearView::SecondarySubtitles,
                    icon: None,
                    value: secondary_summary(s),
                },
            });
            (Some(i18n::menu_subtitles().to_string()), items)
        }
        GearView::SecondarySubtitles => (
            Some(i18n::text(Key::SecondSubtitle).to_string()),
            items_from_entries(menus::secondary_subtitle_track_entries(s, subtitles)),
        ),
        GearView::Audio => (
            Some(i18n::menu_audio().to_string()),
            items_from_entries(menus::audio_track_entries(s)),
        ),
        GearView::Chapters => (
            Some(i18n::text(Key::AccChapters).to_string()),
            chapter_entries(g),
        ),
    }
}
