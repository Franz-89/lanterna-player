//! Builds the list of menu entries from the player state.

use super::model::Action;
use super::model::Aspect;
use super::model::CastMenu;
use super::model::IntroMenu;
use super::model::MenuState;
use super::model::REPEAT_MODES;
use super::model::ROTATIONS;
use super::model::SPEEDS;
use super::model::SUBTITLE_SIZES;
use super::model::SleepMenu;
use super::model::SpeechRun;
use super::model::TranslateRun;
use crate::empty_state::empty::recent_name;
use crate::input::{Command, KeyScope, menu_keys};
use crate::panels::settings::preferences::AbLoop;
use crate::panels::settings::settings_panel::slideshow_interval_values;
use crate::series::sleep::setting_text;
use crate::strings::{self, Key};
use lanterna_core::engine::player::{SECONDARY_SUBTITLE_MAX_POSITION, SECONDARY_SUBTITLE_POSITION};
use lanterna_core::media::profile::BarSet;
use lanterna_core::media::sleep::LADDER;
use lanterna_core::media::sleep::{SleepAction, SleepSetting};
use lanterna_core::settings::choices::{DELAY_STEP_AUDIO_MS, DELAY_STEP_SUB_MS};
use lanterna_core::{ProjectionOverride, StereoLayout};

/// The choices of the 360 submenu, in display order.
pub(crate) fn projection_choices() -> [(Option<ProjectionOverride>, &'static str); 4] {
    let mono = StereoLayout::Mono;
    [
        (None, strings::projection_auto()),
        (
            Some(ProjectionOverride::Equirectangular { stereo: mono }),
            strings::projection_on(),
        ),
        (
            Some(ProjectionOverride::Equirectangular180 { stereo: mono }),
            strings::projection_on_180(),
        ),
        (Some(ProjectionOverride::Flat), strings::projection_off()),
    ]
}

/// 360 submenu choices shared between the context menu and the gear panel.
pub(crate) fn projection_entries(s: &MenuState, with_shortcuts: bool) -> Vec<Entry> {
    let mut items: Vec<Entry> = projection_choices()
        .into_iter()
        .map(|(choice, label)| radio(Action::Projection(choice), label, s.projection == choice))
        .collect();
    if with_shortcuts {
        items.push(Entry::Separator);
        items.push(plain(
            Action::ToggleLevelHorizon,
            strings::text(Key::LevelHorizon),
            s.level_horizon,
            s.is_360 && s.can_level,
        ));
        items.push(plain(
            Action::ResetView,
            menu_keys(
                strings::reset_view(),
                &[Command::ResetView],
                KeyScope::Timed,
            ),
            false,
            s.is_360,
        ));
    } else if s.is_360 {
        items.push(Entry::Separator);
        items.push(plain(Action::ResetView, strings::reset_view(), false, true));
    }
    items
}

/// Rotation radio entries shared between the context menu and the gear panel.
pub(crate) fn rotation_entries(s: &MenuState, enabled: bool) -> Vec<Entry> {
    ROTATIONS
        .into_iter()
        .map(|degrees| Entry::Item {
            action: Action::Rotate(degrees),
            label: format!("{degrees}°"),
            checked: s.prefs.rotation.unwrap_or_default() == degrees,
            radio: true,
            enabled,
        })
        .collect()
}

/// Slideshow interval radio entries for the gear panel.
pub(crate) fn slideshow_interval_entries(current: u32) -> Vec<Entry> {
    let (values, selected) = slideshow_interval_values(current);
    values
        .into_iter()
        .enumerate()
        .map(|(i, secs)| {
            radio(
                Action::SlideshowInterval(secs),
                strings::seek_step(secs),
                i == selected,
            )
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    Item {
        action: Action,
        label: String,
        checked: bool,
        radio: bool,
        enabled: bool,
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
    }
}

fn plain(action: Action, label: impl Into<String>, checked: bool, enabled: bool) -> Entry {
    Entry::Item {
        action,
        label: label.into(),
        checked,
        radio: false,
        enabled,
    }
}

/// The choices of the "Sleep timer" submenu: what to wait for, then what to do at the end.
pub(crate) fn sleep_entries(sleep: &SleepMenu) -> Vec<Entry> {
    let mut items: Vec<Entry> = LADDER
        .iter()
        .map(|setting| {
            let label = match setting {
                SleepSetting::Off => strings::text(Key::SleepOff).to_string(),
                SleepSetting::Minutes(m) => {
                    strings::text_with(Key::SleepMinutes, &[("minutes", &m.to_string())])
                }
                SleepSetting::EndOfFile => strings::text(Key::SleepEndFile).to_string(),
                SleepSetting::EndOfPlaylist => strings::text(Key::SleepEndPlaylist).to_string(),
            };
            radio(
                Action::SleepSetting(*setting),
                label,
                sleep.setting == *setting,
            )
        })
        .collect();
    items.push(Entry::Separator);
    items.extend(SleepAction::ALL.map(|action| {
        let key = match action {
            SleepAction::Pause => Key::SleepThenPause,
            SleepAction::Close => Key::SleepThenClose,
            SleepAction::Suspend => Key::SleepThenSuspend,
            SleepAction::Shutdown => Key::SleepThenShutdown,
        };
        radio(
            Action::SleepAction(action),
            strings::text(key),
            sleep.action == action,
        )
    }));
    items
}

/// The "Sleep timer" submenu: what to wait for, then what to do at the end.
fn sleep_submenu(sleep: &SleepMenu, scope: KeyScope) -> Entry {
    let items = sleep_entries(sleep);
    let title = strings::text(Key::MenuSleepTimer);
    let label = if sleep.setting == SleepSetting::Off {
        menu_keys(title, &[Command::CycleSleepTimer], scope)
    } else {
        let state = setting_text(sleep.setting, sleep.minutes_left);
        menu_keys(
            &strings::text_with(Key::MenuSleepTimerOn, &[("value", &state)]),
            &[Command::CycleSleepTimer],
            scope,
        )
    };
    Entry::Submenu {
        label,
        enabled: true,
        items,
    }
}

/// The "Series intro" submenu: mark where the opening starts and ends, or forget it.
fn intro_submenu(intro: &IntroMenu, scope: KeyScope) -> Entry {
    let start = plain(
        Action::MarkIntroStart,
        menu_keys(
            strings::text(Key::IntroMarkStart),
            &[Command::MarkIntro],
            scope,
        ),
        false,
        intro.can_mark,
    );
    let end_label = match intro.start_at {
        Some(at) => strings::text_with(
            Key::IntroMarkEndFrom,
            &[(
                "time",
                &lanterna_core::common::time_format::format_clock(at),
            )],
        ),
        None => strings::text(Key::IntroMarkEnd).to_string(),
    };
    let end = plain(
        Action::MarkIntroEnd,
        end_label,
        false,
        intro.can_mark && intro.start_at.is_some(),
    );
    let forget = plain(
        Action::ClearIntro,
        strings::text(Key::IntroForget),
        false,
        intro.has_mark,
    );
    Entry::Submenu {
        label: strings::text(Key::MenuIntro).to_string(),
        enabled: true,
        items: vec![start, end, Entry::Separator, forget],
    }
}

pub fn delay_millis(seconds: f64) -> i64 {
    (seconds * 1000.0).round() as i64
}

fn audio_delay_items(delay: f64, enabled: bool, scope: KeyScope) -> [Entry; 2] {
    let ms = delay_millis(delay);
    let value = strings::text_with(Key::MenuDelay, &[("value", &strings::delay_ms(ms))]);
    let keys = [
        Command::AudioDelay(-DELAY_STEP_AUDIO_MS),
        Command::AudioDelay(DELAY_STEP_AUDIO_MS),
    ];
    [
        plain(
            Action::DelayValue,
            menu_keys(&value, &keys, scope),
            false,
            false,
        ),
        plain(
            Action::ResetAudioDelay,
            strings::text(Key::ResetDelay),
            false,
            enabled && delay != 0.0,
        ),
    ]
}

fn subtitle_delay(delay: f64, secondary: bool, enabled: bool, scope: KeyScope) -> Entry {
    let ms = delay_millis(delay);
    let label = strings::text_with(Key::MenuDelay, &[("value", &strings::delay_ms(ms))]);
    let (label, step, earlier, later, reset) = if secondary {
        (
            label,
            "50",
            Action::SecondaryDelay(Some(-50)),
            Action::SecondaryDelay(Some(50)),
            Action::SecondaryDelay(None),
        )
    } else {
        (
            menu_keys(
                &label,
                &[
                    Command::SubtitleDelay(-DELAY_STEP_SUB_MS),
                    Command::SubtitleDelay(DELAY_STEP_SUB_MS),
                ],
                scope,
            ),
            "100",
            Action::SubtitleDelay(-DELAY_STEP_SUB_MS),
            Action::SubtitleDelay(DELAY_STEP_SUB_MS),
            Action::ResetSubtitleDelay,
        )
    };
    let step = strings::text_with(Key::DelayMs, &[("value", step)]);
    Entry::Submenu {
        label,
        enabled,
        items: vec![
            plain(
                earlier,
                strings::text_with(Key::SubtitleEarlier, &[("value", &step)]),
                false,
                true,
            ),
            plain(
                later,
                strings::text_with(Key::SubtitleLater, &[("value", &step)]),
                false,
                true,
            ),
            plain(reset, strings::text(Key::ResetDelay), false, ms != 0),
        ],
    }
}

fn output_devices(s: &MenuState) -> Vec<Entry> {
    let mut items = vec![radio(
        Action::OutputDevice(None),
        strings::text(Key::WindowsDefault),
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

/// The secondary subtitle track entries (Off, other tracks, and optional original track).
pub(crate) fn secondary_subtitle_track_entries(s: &MenuState, subtitles: bool) -> Vec<Entry> {
    let second = s.secondary;
    let mut items = vec![radio(
        Action::SecondarySubtitle(None),
        strings::subtitles_none(),
        second.current.is_none(),
    )];
    items.extend(
        s.subtitles
            .iter()
            .filter(|t| Some(t.id) != s.subtitle_current)
            .map(|t| {
                radio(
                    Action::SecondarySubtitle(Some(t.id)),
                    &t.label,
                    second.current == Some(t.id),
                )
            }),
    );
    if let Some(id) = second.original {
        items.push(plain(
            Action::ShowOriginalSubtitle(id),
            strings::text(Key::SubtitleShowOriginal),
            second.current == Some(id),
            subtitles,
        ));
    }
    items
}

pub(crate) fn has_secondary_subtitles(s: &MenuState, subtitles: bool) -> bool {
    subtitles && s.subtitles.iter().any(|t| Some(t.id) != s.subtitle_current)
}

fn secondary_subtitles(s: &MenuState, subtitles: bool, scope: KeyScope) -> Entry {
    let second = s.secondary;
    let mut items = secondary_subtitle_track_entries(s, subtitles);
    let enabled = second.current.is_some();
    let position = second.position.unwrap_or(SECONDARY_SUBTITLE_POSITION);
    items.extend([
        Entry::Separator,
        subtitle_delay(second.delay, true, enabled, scope),
        Entry::Submenu {
            label: strings::text_with(
                Key::SecondarySubtitlePosition,
                &[("value", &position.to_string())],
            ),
            enabled,
            items: vec![
                plain(
                    Action::SecondaryPosition(position.saturating_sub(5)),
                    strings::text(Key::SubtitleHigher),
                    false,
                    position > 0,
                ),
                plain(
                    Action::SecondaryPosition((position + 5).min(SECONDARY_SUBTITLE_MAX_POSITION)),
                    strings::text(Key::SubtitleLower),
                    false,
                    position < SECONDARY_SUBTITLE_MAX_POSITION,
                ),
                plain(
                    Action::SecondaryPosition(SECONDARY_SUBTITLE_POSITION),
                    strings::text(Key::SubtitleResetPosition),
                    false,
                    position != SECONDARY_SUBTITLE_POSITION,
                ),
            ],
        },
    ]);
    Entry::Submenu {
        label: strings::text(Key::SecondSubtitle).into(),
        enabled: has_secondary_subtitles(s, subtitles),
        items,
    }
}

/// The entry that generates (or stops generating) subtitles, and the language of the speech.
fn speech_items(s: &MenuState) -> [Entry; 2] {
    let (label, enabled) = match s.speech.run {
        SpeechRun::Idle => (
            strings::text(Key::MenuSpeechGenerate).to_string(),
            s.can_generate,
        ),
        SpeechRun::Downloading(percent) => (
            strings::text_with(
                Key::MenuSpeechCancelDownload,
                &[("percent", &percent.to_string())],
            ),
            true,
        ),
        SpeechRun::Generating(percent) => (
            strings::text_with(Key::MenuSpeechStop, &[("percent", &percent.to_string())]),
            true,
        ),
    };
    let running = s.speech.run != SpeechRun::Idle;
    let mut languages = vec![radio(
        Action::SpokenLanguage(None),
        strings::text(Key::SpeechLanguageAuto),
        s.speech.language.is_none(),
    )];
    languages.extend(
        crate::panels::settings::settings_panel::LANGUAGES
            .iter()
            .map(|code| {
                radio(
                    Action::SpokenLanguage(Some((*code).to_string())),
                    strings::language_name(code).unwrap_or(code),
                    s.speech.language.as_deref() == Some(*code),
                )
            }),
    );
    [
        plain(Action::SpeechToggle, label, running, enabled),
        Entry::Submenu {
            label: strings::text(Key::MenuSpeechLanguage).into(),
            enabled: true,
            items: languages,
        },
    ]
}

/// The entry that translates the selected subtitles into the target language, or stops that. When
/// the subtitles cannot be translated the entry stays, greyed, and says why.
fn translate_item(s: &MenuState, subtitles: bool) -> Entry {
    use crate::speech::logic::TranslateAvail;
    let t = &s.translate;
    let language = [("language", t.language.as_str())];
    let (label, enabled) = match t.run {
        TranslateRun::Downloading(percent) => (
            strings::text_with(
                Key::MenuSpeechCancelDownload,
                &[("percent", &percent.to_string())],
            ),
            true,
        ),
        TranslateRun::Translating(percent) => (
            strings::text_with(Key::MenuTranslateStop, &[("percent", &percent.to_string())]),
            true,
        ),
        TranslateRun::Idle => match t.avail {
            TranslateAvail::Ready => (strings::text_with(Key::MenuTranslate, &language), subtitles),
            TranslateAvail::SameLanguage => {
                (strings::text_with(Key::MenuTranslateSame, &language), false)
            }
            TranslateAvail::Pictures => (
                strings::text_with(Key::MenuTranslatePictures, &language),
                false,
            ),
            TranslateAvail::NoSubtitle => {
                (strings::text_with(Key::MenuTranslate, &language), false)
            }
        },
    };
    plain(
        Action::TranslateToggle,
        label,
        t.run != TranslateRun::Idle,
        enabled,
    )
}

pub(crate) fn recent_menu(s: &MenuState) -> Entry {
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
                        false,
                        true,
                    )
                }),
        );
        items.push(Entry::Separator);
    }
    items.push(plain(
        Action::ClearRecent,
        strings::text(Key::ClearRecent),
        false,
        enabled,
    ));
    Entry::Submenu {
        label: strings::text(Key::MenuOpenRecent).into(),
        enabled,
        items,
    }
}

/// The entries of the cast list: the TVs (or a stop entry while casting), then the search.
pub fn build_cast(c: &CastMenu) -> Vec<Entry> {
    let mut entries = Vec::new();
    if c.casting {
        entries.push(plain(
            Action::CastStop,
            strings::text(strings::Key::MenuCastStop),
            false,
            true,
        ));
    } else if c.devices.is_empty() {
        entries.push(plain(
            Action::CastSearch,
            strings::text(strings::Key::MenuCastNone),
            false,
            false,
        ));
    } else {
        for d in &c.devices {
            let label = if d.model.is_empty() {
                d.name.clone()
            } else {
                strings::menu_shortcut(&d.name, &d.model)
            };
            entries.push(plain(Action::CastTo(d.id), label, false, true));
        }
    }
    entries.push(Entry::Separator);
    if c.searching {
        entries.push(plain(
            Action::CastSearch,
            strings::text(strings::Key::MenuCastSearching),
            false,
            false,
        ));
    } else {
        entries.push(plain(
            Action::CastSearch,
            strings::text(strings::Key::MenuCastSearch),
            false,
            true,
        ));
    }
    entries
}

/// Audio track choices shared between the context menu and the gear panel.
pub(crate) fn audio_track_entries(s: &MenuState) -> Vec<Entry> {
    if s.audio.is_empty() {
        vec![plain(
            Action::Audio(0),
            strings::menu_no_tracks(),
            false,
            false,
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
    }
}

/// Builds the `Audio` submenu for the context menu.
fn audio_submenu(s: &MenuState, scope: KeyScope) -> Entry {
    let mut audio = audio_track_entries(s);
    audio.push(Entry::Separator);
    audio.extend(audio_delay_items(
        s.prefs.audio_delay.unwrap_or_default(),
        s.has_media && !s.audio.is_empty(),
        scope,
    ));
    audio.push(Entry::Submenu {
        label: strings::text(Key::MenuOutputDevice).into(),
        enabled: true,
        items: output_devices(s),
    });
    audio.push(plain(
        Action::ToggleClearerDialogue,
        menu_keys(
            strings::text(Key::ClearerDialogue),
            &[Command::ToggleClearerDialogue],
            scope,
        ),
        s.clearer_dialogue,
        true,
    ));
    if s.audio_passthrough {
        audio.push(plain(
            Action::VolumePassthrough,
            strings::text(Key::VolumePassthrough),
            false,
            false,
        ));
    }
    Entry::Submenu {
        label: strings::menu_audio().into(),
        enabled: !s.has_media || s.profile.volume,
        items: audio,
    }
}

/// Subtitle track choices (Off + tracks) shared between the context menu and the gear panel.
pub(crate) fn subtitle_track_entries(s: &MenuState, subtitles: bool) -> Vec<Entry> {
    let mut items = vec![Entry::Item {
        action: Action::Subtitle(None),
        label: strings::subtitles_none().into(),
        checked: s.subtitle_current.is_none(),
        radio: true,
        enabled: subtitles,
    }];
    items.extend(s.subtitles.iter().map(|t| {
        radio(
            Action::Subtitle(Some(t.id)),
            t.label.clone(),
            s.subtitle_current == Some(t.id),
        )
    }));
    items
}

/// Builds the `Subtitles` submenu for the context menu.
fn subtitles_submenu(s: &MenuState, subtitles: bool, scope: KeyScope) -> Entry {
    let mut items = subtitle_track_entries(s, subtitles);
    items.push(Entry::Separator);
    items.push(plain(
        Action::LoadSubtitles,
        strings::load_subtitles(),
        false,
        subtitles,
    ));
    items.push(subtitle_delay(
        s.prefs.sub_delay.unwrap_or_default(),
        false,
        subtitles,
        scope,
    ));
    let mut appearance = vec![Entry::Submenu {
        label: strings::text(Key::SubtitleSize).into(),
        enabled: true,
        items: SUBTITLE_SIZES
            .into_iter()
            .map(|(size, key)| {
                radio(
                    Action::SubtitleSize(size),
                    strings::text(key),
                    size == s.subtitle_size,
                )
            })
            .collect(),
    }];
    appearance.push(plain(
        Action::ToggleSubtitleBackground,
        strings::text(Key::SubtitleBackground),
        s.subtitle_background,
        true,
    ));
    if s.sub_style.shown {
        appearance.push(if s.sub_style.no_encoder {
            plain(
                Action::ToggleKeepSubStyle,
                strings::text(Key::MenuKeepSubStyleNoEncoder),
                false,
                false,
            )
        } else {
            plain(
                Action::ToggleKeepSubStyle,
                strings::text(Key::MenuKeepSubStyle),
                s.sub_style.on,
                true,
            )
        });
    }
    items.push(Entry::Submenu {
        label: strings::text(Key::SubtitleAppearance).into(),
        enabled: true,
        items: appearance,
    });
    items.push(secondary_subtitles(s, subtitles, scope));
    let sync = s.subtitle_sync;
    let sync_label = match sync.progress {
        Some(percent) => strings::text_with(
            Key::SubtitleSyncCancel,
            &[("percent", &percent.to_string())],
        ),
        None => strings::text(Key::SubtitleSyncAudio).into(),
    };
    if sync.undo {
        items.push(plain(
            Action::UndoSubtitleSync,
            strings::text(Key::SubtitleSyncUndo),
            false,
            subtitles,
        ));
    } else {
        items.push(plain(
            Action::SubtitleSync,
            sync_label,
            false,
            sync.progress.is_some() || (subtitles && sync.enabled),
        ));
    }
    items.extend(speech_items(s));
    items.push(translate_item(s, subtitles));
    Entry::Submenu {
        label: strings::menu_subtitles().into(),
        // Open without a file and for music too: it holds preferences. A picture has no use for them.
        enabled: !s.has_media || s.profile.volume,
        items,
    }
}

/// Speed choices shared between the context menu and the gear panel.
pub(crate) fn speed_entries(s: &MenuState) -> Vec<Entry> {
    SPEEDS
        .iter()
        .map(|v| {
            radio(
                Action::Speed(*v),
                strings::speed_label(*v),
                (s.speed - v).abs() < 0.005,
            )
        })
        .collect()
}

/// Builds the `Speed` submenu for the context menu.
fn speed_submenu(s: &MenuState) -> Entry {
    Entry::Submenu {
        label: strings::menu_speed().into(),
        enabled: s.has_media && s.profile.speed,
        items: speed_entries(s),
    }
}

/// Builds the `Zoom` submenu for flat images.
fn zoom_submenu(s: &MenuState, scope: KeyScope) -> Entry {
    let enabled = s.has_media && s.profile.zoom_pan && !s.is_360;
    let is_fit = s.image_view.is_none_or(|v| v.fit);
    let is_actual = s
        .image_view
        .is_some_and(|v| !v.fit && (v.scale - 1.0).abs() < 0.005);
    Entry::Submenu {
        label: strings::text(Key::MenuZoom).into(),
        enabled,
        items: vec![
            Entry::Item {
                action: Action::ImageFit,
                label: menu_keys(
                    strings::text(Key::ZoomFit),
                    &[Command::ImageResetView],
                    scope,
                ),
                checked: is_fit,
                radio: true,
                enabled,
            },
            Entry::Item {
                action: Action::ImageActualSize,
                label: menu_keys(
                    strings::text(Key::ZoomActual),
                    &[Command::ImageToggleActualSize],
                    scope,
                ),
                checked: is_actual,
                radio: true,
                enabled,
            },
            Entry::Separator,
            plain(
                Action::ImageZoomIn,
                menu_keys(
                    strings::text(Key::ShortcutZoomIn),
                    &[Command::ImageZoom(1)],
                    scope,
                ),
                false,
                enabled,
            ),
            plain(
                Action::ImageZoomOut,
                menu_keys(
                    strings::text(Key::ShortcutZoomOut),
                    &[Command::ImageZoom(-1)],
                    scope,
                ),
                false,
                enabled,
            ),
        ],
    }
}

pub(crate) fn chapter_label(index: usize, title: &str) -> String {
    strings::chapter(
        index,
        lanterna_core::media::chapters::shown_title(title).unwrap_or(""),
    )
}

/// Chapter labels, checked state and load-bound actions for both playback menus.
pub(crate) fn chapter_entries(s: &MenuState, timestamps: bool) -> Vec<Entry> {
    let Some(load) = s.loaded_at else {
        return Vec::new();
    };
    s.chapters
        .iter()
        .map(|(index, title, start)| {
            let label = chapter_label(*index, title);
            let label = if timestamps {
                strings::menu_shortcut(&label, &crate::platform::util::fmt_time(*start))
            } else {
                label
            };
            let mut entry = radio(
                Action::Chapter {
                    load,
                    index: *index,
                },
                label,
                s.chapter_current == Some(*index),
            );
            if let Entry::Item { enabled, .. } = &mut entry {
                *enabled = !s.cast.casting;
            }
            entry
        })
        .collect()
}

/// The entries of the menu for `s`, in display order.
pub fn build(s: &MenuState) -> Vec<Entry> {
    let scope = KeyScope::for_state(s.has_media, s.profile);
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
    if s.profile.bar == BarSet::Model {
        return build_model(s, scope, can.playlist);
    }
    let aspects = Aspect::ALL
        .iter()
        .map(|a| radio(Action::Aspect(*a), a.label(), s.aspect == *a))
        .collect();
    let spherical = projection_entries(s, true);
    let mut playback = Vec::new();
    // The playback menu of a picture is its own; the bar tells which one the file has.
    match s.profile.bar {
        BarSet::Picture => {
            playback.extend([
                plain(
                    Action::PreviousFile,
                    menu_keys(strings::acc_previous(), &[Command::PreviousFile], scope),
                    false,
                    s.has_previous,
                ),
                plain(
                    Action::NextFile,
                    menu_keys(strings::acc_next(), &[Command::NextFile], scope),
                    false,
                    s.has_next,
                ),
                plain(
                    Action::ToggleSlideshow,
                    menu_keys(
                        strings::text(Key::Slideshow),
                        &[Command::ToggleSlideshow],
                        scope,
                    ),
                    s.slideshow,
                    s.has_media && (s.slideshow || s.playlist_count > 1),
                ),
            ]);
            // The label says what the entry does now, so it carries no check.
            if s.has_media && s.can_motion {
                playback.push(plain(
                    Action::ToggleMotion,
                    menu_keys(
                        strings::text(if s.motion {
                            Key::MotionStop
                        } else {
                            Key::MotionPlay
                        }),
                        &[Command::ToggleMotion],
                        scope,
                    ),
                    false,
                    true,
                ));
            }
            playback.push(Entry::Separator);
        }
        BarSet::Timeline | BarSet::Compact | BarSet::Model => {}
    }
    playback.extend([
        speed_submenu(s),
        Entry::Submenu {
            label: menu_keys(
                strings::text(Key::MenuRepeat),
                &[Command::CycleRepeat],
                scope,
            ),
            enabled: s.has_media,
            items: REPEAT_MODES
                .into_iter()
                .map(|(mode, key)| {
                    radio(Action::Repeat(mode), strings::text(key), s.repeat == mode)
                })
                .collect(),
        },
        plain(
            Action::RepeatAb,
            menu_keys(
                strings::text(crate::panels::settings::preferences::ab_menu_key(s.ab_loop)),
                &[Command::RepeatAb],
                scope,
            ),
            s.ab_loop != AbLoop::Off,
            s.can_repeat_ab,
        ),
        plain(
            Action::ToggleShuffle,
            strings::text(Key::MenuShuffle),
            s.shuffled,
            can.shuffle,
        ),
        plain(
            Action::OpenPlaylist,
            menu_keys(
                strings::text(Key::PlaylistTitle),
                &[Command::ShowPlaylist],
                scope,
            ),
            false,
            can.playlist,
        ),
    ]);
    if s.profile.intro_menu {
        playback.push(intro_submenu(&s.intro, scope));
    }
    if s.profile.sleep_timer {
        playback.push(sleep_submenu(&s.sleep, scope));
    }
    playback.push(plain(
        Action::PhoneRemote,
        strings::text(Key::RemoteMenu),
        s.remote_on,
        !s.pip,
    ));
    if !s.chapters.is_empty() && s.loaded_at.is_some() {
        playback.push(Entry::Submenu {
            label: strings::text(Key::AccChapters).into(),
            enabled: true,
            items: chapter_entries(s, true),
        });
    }
    let mut video_items = vec![plain(
        Action::ShowStatistics,
        menu_keys(
            strings::text(Key::StatisticsTitle),
            &[Command::ShowStatistics],
            scope,
        ),
        false,
        s.has_media && !s.pip,
    )];
    if s.profile.zoom_pan {
        video_items.push(zoom_submenu(s, scope));
    }
    if s.profile.image_pipeline {
        video_items.push(plain(
            Action::ShowImageInfo,
            menu_keys(
                strings::text(Key::ImageInfo),
                &[Command::ShowImageInfo],
                scope,
            ),
            false,
            s.has_media && !s.pip,
        ));
    }
    // R turns the picture, and in the 360 view (where Rotate is off) it resets the view instead.
    let rotate_label = if scope == KeyScope::Image && !s.is_360 {
        menu_keys(
            strings::text(Key::MenuRotate),
            &[Command::RotateStep(1)],
            scope,
        )
    } else {
        strings::text(Key::MenuRotate).into()
    };
    video_items.extend([
        Entry::Submenu {
            label: strings::menu_aspect().into(),
            enabled: can.aspect,
            items: aspects,
        },
        plain(
            Action::ToggleFillScreen,
            menu_keys(
                strings::text(Key::MenuFillScreen),
                &[Command::ToggleFillScreen],
                scope,
            ),
            s.fill_screen,
            can.fill_screen,
        ),
        Entry::Submenu {
            label: rotate_label,
            enabled: can.rotate,
            items: rotation_entries(s, can.rotate),
        },
        Entry::Submenu {
            label: strings::menu_360().into(),
            enabled: can.view360,
            items: spherical,
        },
        log_colors_submenu(s, can.log_colors),
        Entry::Separator,
        plain(
            Action::Screenshot,
            menu_keys(strings::menu_screenshot(), &[Command::Screenshot], scope),
            false,
            can.screenshot,
        ),
    ]);
    vec![
        audio_submenu(s, scope),
        subtitles_submenu(s, can.subtitles, scope),
        Entry::Submenu {
            label: strings::menu_playback().into(),
            enabled: s.has_media || !s.pip,
            items: playback,
        },
        Entry::Submenu {
            label: strings::menu_video().into(),
            enabled: s.has_media,
            items: video_items,
        },
        Entry::Separator,
        plain(
            Action::ToggleTopmost,
            strings::always_on_top(),
            s.topmost || s.pip,
            !s.pip,
        ),
        plain(
            Action::TogglePip,
            menu_keys(
                strings::picture_in_picture(),
                &[Command::TogglePip],
                KeyScope::Timed,
            ),
            s.pip,
            can.pip,
        ),
        Entry::Submenu {
            label: strings::text(strings::Key::MenuCast).into(),
            enabled: s.has_media && s.profile.cast,
            items: build_cast(&s.cast),
        },
        Entry::Separator,
        Entry::Submenu {
            label: strings::text(Key::MenuOpen).into(),
            enabled: true,
            items: vec![
                plain(
                    Action::OpenFile,
                    menu_keys(strings::menu_open_file(), &[Command::OpenFile], scope),
                    false,
                    true,
                ),
                plain(
                    Action::OpenAddress,
                    menu_keys(
                        strings::text(Key::MenuAddress),
                        &[Command::OpenAddress],
                        scope,
                    ),
                    false,
                    true,
                ),
            ],
        },
        recent_menu(s),
        plain(
            Action::OpenSettings,
            menu_keys(strings::menu_settings(), &[Command::OpenSettings], scope),
            false,
            true,
        ),
        plain(Action::OpenAbout, strings::menu_about(), false, true),
    ]
}

/// The menu of a 3D model: the playback menu has the files and the playlist, a group of its own has
/// the view; there is no sound, subtitle, speed, aspect, screenshot or TV entry.
fn build_model(s: &MenuState, scope: KeyScope, playlist: bool) -> Vec<Entry> {
    vec![
        Entry::Submenu {
            label: strings::menu_playback().into(),
            enabled: s.has_media,
            items: vec![
                plain(
                    Action::PreviousFile,
                    menu_keys(strings::acc_previous(), &[Command::PreviousFile], scope),
                    false,
                    s.has_previous,
                ),
                plain(
                    Action::NextFile,
                    menu_keys(strings::acc_next(), &[Command::NextFile], scope),
                    false,
                    s.has_next,
                ),
                Entry::Separator,
                plain(
                    Action::OpenPlaylist,
                    menu_keys(
                        strings::text(Key::PlaylistTitle),
                        &[Command::ShowPlaylist],
                        scope,
                    ),
                    false,
                    playlist,
                ),
            ],
        },
        Entry::Submenu {
            label: strings::text(Key::ModelFiles).into(),
            enabled: s.has_media,
            items: vec![
                plain(
                    Action::ModelReset,
                    menu_keys(strings::reset_view(), &[Command::ModelResetView], scope),
                    false,
                    s.has_media,
                ),
                plain(
                    Action::ToggleTurntable,
                    menu_keys(
                        strings::text(Key::ModelAutoRotate),
                        &[Command::ToggleTurntable],
                        scope,
                    ),
                    s.model_turntable,
                    s.has_media,
                ),
                plain(
                    Action::ToggleWireframe,
                    menu_keys(
                        strings::text(Key::ModelWireframe),
                        &[Command::ToggleWireframe],
                        scope,
                    ),
                    s.model_wireframe,
                    s.has_media,
                ),
                plain(
                    Action::ShowImageInfo,
                    menu_keys(
                        strings::text(Key::ImageInfo),
                        &[Command::ShowImageInfo],
                        scope,
                    ),
                    false,
                    s.has_media && !s.pip,
                ),
            ],
        },
        Entry::Separator,
        plain(
            Action::ToggleTopmost,
            strings::always_on_top(),
            s.topmost,
            true,
        ),
        Entry::Separator,
        Entry::Submenu {
            label: strings::text(Key::MenuOpen).into(),
            enabled: true,
            items: vec![
                plain(
                    Action::OpenFile,
                    menu_keys(strings::menu_open_file(), &[Command::OpenFile], scope),
                    false,
                    true,
                ),
                plain(
                    Action::OpenAddress,
                    menu_keys(
                        strings::text(Key::MenuAddress),
                        &[Command::OpenAddress],
                        scope,
                    ),
                    false,
                    true,
                ),
            ],
        },
        recent_menu(s),
        plain(
            Action::OpenSettings,
            menu_keys(strings::menu_settings(), &[Command::OpenSettings], scope),
            false,
            true,
        ),
        plain(Action::OpenAbout, strings::menu_about(), false, true),
    ]
}

/// The log recording conversions: off, one per camera format, and the user's own `.cube` file.
fn log_colors_submenu(s: &MenuState, enabled: bool) -> Entry {
    use lanterna_core::media::log_video::{LogColors, LogProfile};
    let mut items = vec![Entry::Item {
        action: Action::LogColors(LogColors::Off),
        label: strings::text(Key::LogColorsOff).into(),
        checked: s.log_colors.is_off(),
        radio: true,
        enabled,
    }];
    items.extend(LogProfile::ALL.into_iter().map(|profile| Entry::Item {
        action: Action::LogColors(LogColors::Profile(profile)),
        label: profile.label().into(),
        checked: s.log_colors == LogColors::Profile(profile),
        radio: true,
        enabled,
    }));
    items.push(Entry::Separator);
    items.push(Entry::Item {
        action: Action::LoadLut,
        label: strings::text(Key::MenuLogColorsLut).into(),
        checked: s.log_colors.lut_path().is_some(),
        radio: false,
        enabled,
    });
    Entry::Submenu {
        label: strings::text(Key::MenuLogColors).into(),
        enabled,
        items,
    }
}
