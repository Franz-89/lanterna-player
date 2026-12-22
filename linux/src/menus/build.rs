//! Building the menu entries from the menu state, with the helpers that turn choices into keys and labels.

use super::*;
use lanterna_core::media::profile::BarSet;

mod chapters;
mod picture;
mod speech;
mod timers;
mod tracks;

pub(crate) use chapters::*;
pub(crate) use picture::*;
pub(crate) use speech::*;
pub(crate) use timers::*;
pub(crate) use tracks::*;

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

pub(super) fn radio(action: Action, label: impl Into<String>, checked: bool) -> Entry {
    radio_when(action, label, checked, true)
}

/// A radio entry that can be greyed out.
pub(super) fn radio_when(
    action: Action,
    label: impl Into<String>,
    checked: bool,
    enabled: bool,
) -> Entry {
    Entry::Item {
        action,
        label: label.into(),
        checked,
        radio: true,
        enabled,
        accel: None,
    }
}

/// A check entry.
pub(super) fn toggle(
    action: Action,
    label: impl Into<String>,
    checked: bool,
    enabled: bool,
    accel: Option<&'static str>,
) -> Entry {
    Entry::Item {
        action,
        label: label.into(),
        checked,
        radio: false,
        enabled,
        accel,
    }
}

/// Milliseconds of a delay in seconds.
pub fn delay_millis(seconds: f64) -> i64 {
    (seconds * 1000.0).round() as i64
}

/// A label followed by the keys of `commands` for videos, taken from the keyboard table the F1
/// panel shows.
pub(super) fn menu_keys(label: &str, commands: &[Command]) -> String {
    menu_keys_in(label, commands, KeyScope::Timed)
}

/// A label followed by the keys of `commands` in `scope`: the binding made for that scope first,
/// then one that acts in it.
pub(super) fn menu_keys_in(label: &str, commands: &[Command], scope: KeyScope) -> String {
    let keys: Vec<String> = commands
        .iter()
        .filter_map(|cmd| input::binding_for(*cmd, scope))
        .map(|b| input::caps(b, false).join("+"))
        .collect();
    i18n::menu_keys(label, &keys.join(" / "))
}

pub(super) fn output_devices(s: &MenuState) -> Vec<Entry> {
    let mut items = vec![radio(
        Action::OutputDevice(None),
        i18n::output_device_default(),
        s.audio_device.is_none(),
    )];
    for device in s.audio_devices.iter().filter(|d| d.name != "auto") {
        items.push(radio(
            Action::OutputDevice(Some(device.name.clone())),
            device.description.clone(),
            s.audio_device.as_ref() == Some(&device.name),
        ));
    }
    items
}

pub(super) fn recent_menu(s: &MenuState) -> Entry {
    let enabled = s.remember_recent && !s.recent.is_empty();
    let mut items = Vec::new();
    if enabled {
        items.extend(
            s.recent
                .iter()
                .take(lanterna_core::settings::choices::RECENT_MENU_LIMIT)
                .map(|path| {
                    plain(
                        Action::OpenRecent(path.clone()),
                        recent_name(path),
                        true,
                        None,
                    )
                }),
        );
        items.push(Entry::Separator);
    }
    items.push(plain(
        Action::ClearRecent,
        i18n::clear_recent(),
        enabled,
        None,
    ));
    Entry::Submenu {
        label: i18n::menu_open_recent().into(),
        enabled,
        items,
    }
}

pub(super) fn plain(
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
            i18n::text(i18n::Key::MenuCastStop),
            true,
            None,
        ));
    } else if c.devices.is_empty() {
        entries.push(plain(
            Action::CastSearch,
            i18n::text(i18n::Key::MenuCastNone),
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
            i18n::text(i18n::Key::MenuCastSearching),
            false,
            None,
        ));
    } else {
        entries.push(plain(
            Action::CastSearch,
            i18n::text(i18n::Key::MenuCastSearch),
            true,
            None,
        ));
    }
    entries
}

/// The entries of the menu for `s`, in display order.
pub fn build(s: &MenuState) -> Vec<Entry> {
    // Fill screen and rotation do not apply to a sphere, which has its own view.
    let can = lanterna_core::media::commands::capabilities(
        &lanterna_core::media::commands::CommandContext {
            has_media: s.has_media,
            profile: s.profile,
            is_360: s.is_360,
            loading: s.loading,
            pip: s.pip,
            playlist_count: s.playlist_count,
        },
    );
    let scope = KeyScope::for_state(s.has_media, s.profile);
    // Repeating and the statistics have no meaning for a 3D model.
    let model = s.has_media && s.profile.keys == KeyScope::Model;
    let mut audio = audio_track_entries(s);
    audio.push(Entry::Separator);
    audio.extend(audio_delay_items(
        s.audio_delay,
        s.has_media && !s.audio.is_empty(),
    ));
    audio.push(Entry::Submenu {
        label: i18n::menu_output_device().into(),
        enabled: true,
        items: output_devices(s),
    });
    audio.push(toggle(
        Action::ToggleClearerDialogue,
        i18n::clearer_dialogue(),
        s.clearer_dialogue,
        true,
        Some("d"),
    ));
    if s.audio_passthrough {
        audio.push(plain(
            Action::VolumePassthrough,
            i18n::text(i18n::Key::VolumePassthrough),
            false,
            None,
        ));
    }
    let mut subtitles = subtitle_track_entries(s, can.subtitles);
    subtitles.push(Entry::Separator);
    subtitles.push(plain(
        Action::LoadSubtitles,
        i18n::load_subtitles(),
        can.subtitles,
        None,
    ));
    subtitles.push(subtitle_delay(s.sub_delay, false, can.subtitles));
    let mut appearance = vec![Entry::Submenu {
        label: i18n::subtitle_size().into(),
        enabled: true,
        items: SUBTITLE_SIZES
            .into_iter()
            .map(|(size, key)| {
                radio(
                    Action::SubtitleSize(size),
                    i18n::text(key),
                    size == s.subtitle_size,
                )
            })
            .collect(),
    }];
    appearance.push(toggle(
        Action::ToggleSubtitleBackground,
        i18n::subtitle_background(),
        s.subtitle_background,
        true,
        None,
    ));
    if s.sub_style.shown {
        appearance.push(if s.sub_style.no_encoder {
            toggle(
                Action::ToggleKeepSubStyle,
                i18n::text(Key::MenuKeepSubStyleNoEncoder),
                false,
                false,
                None,
            )
        } else {
            toggle(
                Action::ToggleKeepSubStyle,
                i18n::text(Key::MenuKeepSubStyle),
                s.sub_style.on,
                true,
                None,
            )
        });
    }
    subtitles.push(Entry::Submenu {
        label: i18n::text(Key::SubtitleAppearance).into(),
        enabled: true,
        items: appearance,
    });
    subtitles.push(secondary_subtitles(s, can.subtitles));
    subtitles.push(sync_entry(s, can.subtitles));
    subtitles.extend(speech_items(s));
    subtitles.push(translate_item(s));
    let speeds = speed_entries(s);
    let aspects = Aspect::ALL
        .iter()
        .map(|a| radio(Action::Aspect(*a), a.label(), s.aspect == *a))
        .collect();
    let spherical = projection_entries(s);
    // The playback menu of a picture is its own; the bar tells which one the file has.
    let mut playback = match s.profile.bar {
        BarSet::Picture => picture_playback(s, scope),
        BarSet::Model => model_playback(s, scope),
        BarSet::Timeline | BarSet::Compact => Vec::new(),
    };
    playback.extend([
        Entry::Submenu {
            label: i18n::menu_speed().into(),
            enabled: s.has_media && s.profile.speed,
            items: speeds,
        },
        Entry::Submenu {
            label: menu_keys(i18n::menu_repeat(), &[Command::CycleRepeat]),
            enabled: s.has_media && !model,
            items: REPEAT_MODES
                .into_iter()
                .map(|(mode, key)| radio(Action::Repeat(mode), i18n::text(key), s.repeat == mode))
                .collect(),
        },
        toggle(
            Action::RepeatAb,
            i18n::text(crate::controls::model::ab_menu_key(s.ab_loop)),
            s.ab_loop != AbLoop::Off,
            s.can_repeat_ab,
            Some("b"),
        ),
        toggle(
            Action::ToggleShuffle,
            i18n::text(i18n::Key::MenuShuffle),
            s.shuffled,
            can.shuffle,
            None,
        ),
        plain(
            Action::OpenPlaylist,
            i18n::text(i18n::Key::PlaylistTitle),
            can.playlist,
            Some("<Control>p"),
        ),
    ]);
    if s.profile.intro_menu {
        playback.push(intro_submenu(&s.intro));
    }
    if s.profile.sleep_timer {
        playback.push(sleep_submenu(&s.sleep));
    }
    playback.push(toggle(
        Action::PhoneRemote,
        i18n::text(Key::RemoteMenu),
        s.remote_on,
        !s.pip,
        None,
    ));
    if !s.chapters.is_empty() {
        playback.push(Entry::Submenu {
            label: i18n::text(Key::AccChapters).into(),
            enabled: true,
            items: chapter_entries(s),
        });
    }
    // R turns the picture; in the 360 view (where Rotate is off) it resets the view instead.
    let rotate_label = if scope == KeyScope::Image && !s.is_360 {
        menu_keys_in(
            i18n::text(i18n::Key::MenuRotate),
            &[Command::RotateStep(1)],
            scope,
        )
    } else {
        i18n::text(i18n::Key::MenuRotate).to_owned()
    };
    let mut video_items = vec![
        plain(
            Action::ShowStatistics,
            i18n::text(i18n::Key::StatisticsTitle),
            s.has_media && !s.pip && !model,
            Some("<Control>i"),
        ),
        Entry::Submenu {
            label: i18n::menu_aspect().into(),
            enabled: can.aspect,
            items: aspects,
        },
        toggle(
            Action::ToggleFillScreen,
            i18n::text(i18n::Key::MenuFillScreen),
            s.fill_screen,
            can.fill_screen,
            can.fill_screen.then_some("z"),
        ),
        Entry::Submenu {
            label: rotate_label,
            enabled: can.rotate,
            items: rotation_entries(s, can.rotate),
        },
        Entry::Submenu {
            label: i18n::menu_360().into(),
            enabled: can.view360,
            items: spherical,
        },
        log_colors_submenu(s, can.log_colors),
        Entry::Separator,
        plain(
            Action::Screenshot,
            i18n::text(i18n::Key::MenuScreenshot),
            can.screenshot,
            Some("<Control>s"),
        ),
    ];
    let mut picture_at = 1;
    if s.profile.zoom_pan {
        video_items.insert(picture_at, zoom_submenu(s, scope));
        picture_at += 1;
    }
    if s.profile.image_pipeline {
        // Right after Zoom, with the other picture entries. The key is shown only where it acts:
        // I is Picture-in-Picture outside the picture scope.
        let info_label = if scope == KeyScope::Image {
            menu_keys_in(i18n::text(Key::ImageInfo), &[Command::ShowImageInfo], scope)
        } else {
            i18n::text(Key::ImageInfo).to_owned()
        };
        video_items.insert(
            picture_at,
            plain(
                Action::ShowImageInfo,
                info_label,
                s.has_media && !s.pip,
                None,
            ),
        );
    }
    // Statistics sit in this menu, so it stays reachable for music, where the rest is off.
    let has_video_menu = (s.has_media && !s.pip)
        || can.aspect
        || can.fill_screen
        || can.rotate
        || can.view360
        || can.log_colors
        || can.screenshot
        || (s.has_media && (s.profile.zoom_pan || s.profile.image_pipeline));
    vec![
        Entry::Submenu {
            label: i18n::menu_audio().into(),
            enabled: !s.has_media || s.profile.volume,
            items: audio,
        },
        Entry::Submenu {
            label: i18n::menu_subtitles().into(),
            // Open without a file and for music too: it holds preferences. A picture has no use for them.
            enabled: !s.has_media || s.profile.volume,
            items: subtitles,
        },
        Entry::Submenu {
            label: i18n::menu_playback().into(),
            enabled: s.has_media || !s.pip,
            items: playback,
        },
        Entry::Submenu {
            label: i18n::menu_video().into(),
            enabled: has_video_menu,
            items: video_items,
        },
        Entry::Separator,
        plain(
            Action::TogglePip,
            i18n::picture_in_picture(),
            can.pip,
            Some("i"),
        ),
        Entry::Submenu {
            label: i18n::text(i18n::Key::MenuCast).into(),
            enabled: s.has_media && s.profile.cast,
            items: build_cast(&s.cast),
        },
        Entry::Separator,
        Entry::Submenu {
            label: i18n::text(i18n::Key::MenuOpen).into(),
            enabled: true,
            items: vec![
                plain(
                    Action::OpenFile,
                    i18n::menu_open_file(),
                    true,
                    Some("<Control>o"),
                ),
                plain(
                    Action::OpenAddress,
                    i18n::text(i18n::Key::MenuAddress),
                    true,
                    Some("<Control>l"),
                ),
            ],
        },
        recent_menu(s),
        plain(
            Action::OpenSettings,
            i18n::menu_settings(),
            !s.pip,
            Some("<Control>comma"),
        ),
        plain(Action::OpenAbout, i18n::menu_about(), !s.pip, None),
    ]
}

/// The log recording conversions: off, one per camera format, and the user's own `.cube` file.
fn log_colors_submenu(s: &MenuState, enabled: bool) -> Entry {
    use lanterna_core::media::log_video::{LogColors, LogProfile};
    let mut items = vec![radio_when(
        Action::LogColors(LogColors::Off),
        i18n::text(i18n::Key::LogColorsOff),
        s.log_colors.is_off(),
        enabled,
    )];
    items.extend(LogProfile::ALL.into_iter().map(|profile| {
        radio_when(
            Action::LogColors(LogColors::Profile(profile)),
            profile.label(),
            s.log_colors == LogColors::Profile(profile),
            enabled,
        )
    }));
    items.push(Entry::Separator);
    items.push(toggle(
        Action::LoadLut,
        i18n::text(i18n::Key::MenuLogColorsLut),
        s.log_colors.lut_path().is_some(),
        enabled,
        None,
    ));
    Entry::Submenu {
        label: i18n::text(i18n::Key::MenuLogColors).into(),
        enabled,
        items,
    }
}
