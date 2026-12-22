//! Building the menu entries from the menu state, with the helpers that turn choices into keys and labels.

use super::*;

use lanterna_core::engine::player::{SECONDARY_SUBTITLE_MAX_POSITION, SECONDARY_SUBTITLE_POSITION};

/// The choices of the 360 submenu, in display order, with the key the menu action carries.
pub fn projection_choices() -> [(Option<ProjectionOverride>, &'static str, &'static str); 4] {
    let mono = StereoLayout::Mono;
    [
        (None, "auto", i18n::projection_auto()),
        (
            Some(ProjectionOverride::Equirectangular { stereo: mono }),
            "on",
            i18n::projection_on(),
        ),
        (
            Some(ProjectionOverride::Equirectangular180 { stereo: mono }),
            "on180",
            i18n::projection_on_180(),
        ),
        (
            Some(ProjectionOverride::Flat),
            "off",
            i18n::projection_off(),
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

/// The entry that generates (or stops generating) subtitles, and the language of the speech.
pub(super) fn speech_items(s: &MenuState) -> [Entry; 2] {
    let (label, enabled) = match s.speech.run {
        SpeechRun::Idle => (
            i18n::text(Key::MenuSpeechGenerate).to_string(),
            s.can_generate,
        ),
        SpeechRun::Downloading(percent) => (
            i18n::text_with(
                Key::MenuSpeechCancelDownload,
                &[("percent", &percent.to_string())],
            ),
            true,
        ),
        SpeechRun::Generating(percent) => (
            i18n::text_with(Key::MenuSpeechStop, &[("percent", &percent.to_string())]),
            true,
        ),
    };
    let mut languages = vec![radio(
        Action::SpokenLanguage(None),
        i18n::text(Key::SpeechLanguageAuto),
        s.speech.language.is_none(),
    )];
    languages.extend(crate::panels::settings::LANGUAGES.iter().map(|code| {
        radio(
            Action::SpokenLanguage(Some((*code).to_string())),
            i18n::language_name(code).unwrap_or(code),
            s.speech.language.as_deref() == Some(*code),
        )
    }));
    [
        plain(Action::SpeechToggle, label, enabled, None),
        Entry::Submenu {
            label: i18n::text(Key::MenuSpeechLanguage).into(),
            enabled: true,
            items: languages,
        },
    ]
}

/// The entry that translates the selected subtitles into the target language, or stops that. When
/// the subtitles cannot be translated the entry stays, greyed, and says why.
pub(super) fn translate_item(s: &MenuState) -> Entry {
    use crate::speech::logic::TranslateAvail;
    let t = &s.translate;
    let language = [("language", t.language.as_str())];
    let (label, enabled) = match t.run {
        TranslateRun::Downloading(percent) => (
            i18n::text_with(
                Key::MenuSpeechCancelDownload,
                &[("percent", &percent.to_string())],
            ),
            true,
        ),
        TranslateRun::Translating(percent) => (
            i18n::text_with(Key::MenuTranslateStop, &[("percent", &percent.to_string())]),
            true,
        ),
        TranslateRun::Idle => match t.avail {
            TranslateAvail::Ready => (
                i18n::text_with(Key::MenuTranslate, &language),
                s.profile.subtitles,
            ),
            TranslateAvail::SameLanguage => {
                (i18n::text_with(Key::MenuTranslateSame, &language), false)
            }
            TranslateAvail::Pictures => (
                i18n::text_with(Key::MenuTranslatePictures, &language),
                false,
            ),
            TranslateAvail::NoSubtitle => (i18n::text_with(Key::MenuTranslate, &language), false),
        },
    };
    plain(Action::TranslateToggle, label, enabled, None)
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

/// The slideshow interval choices as radio entries (the seconds the picture stays), with the
/// current one checked; an interval that is not on the list is shown too.
pub fn slideshow_interval_entries(current: u32) -> Vec<Entry> {
    let (values, selected) = crate::panels::settings::slideshow_interval_values(current);
    values
        .into_iter()
        .enumerate()
        .map(|(i, secs)| {
            radio(
                Action::SlideshowInterval(secs),
                i18n::seek_step(secs),
                i == selected,
            )
        })
        .collect()
}

/// The rotation choices as radio entries.
pub fn rotation_entries(s: &MenuState, enabled: bool) -> Vec<Entry> {
    ROTATIONS
        .into_iter()
        .map(|degrees| {
            radio_when(
                Action::Rotate(degrees),
                format!("{degrees}\u{b0}"),
                s.rotation == degrees,
                enabled,
            )
        })
        .collect()
}

/// The choices of the 360 submenu: the modes, then the horizon and the view.
pub fn projection_entries(s: &MenuState) -> Vec<Entry> {
    let mut spherical: Vec<Entry> = projection_choices()
        .into_iter()
        .map(|(choice, _, label)| radio(Action::Projection(choice), label, s.projection == choice))
        .collect();
    spherical.push(Entry::Separator);
    spherical.push(toggle(
        Action::ToggleLevelHorizon,
        i18n::text(i18n::Key::LevelHorizon),
        s.level_horizon,
        s.is_360 && s.can_level,
        None,
    ));
    spherical.push(plain(
        Action::ResetView,
        i18n::reset_view(),
        s.is_360,
        s.is_360.then_some("r"),
    ));
    spherical
}

/// The Zoom submenu of a flat picture.
fn zoom_submenu(s: &MenuState, scope: KeyScope) -> Entry {
    let enabled = s.has_media && s.profile.zoom_pan && !s.is_360;
    let fit = s.image_view.is_none_or(|v| v.fit);
    let actual = s
        .image_view
        .is_some_and(|v| !v.fit && (v.scale - 1.0).abs() < 0.005);
    Entry::Submenu {
        label: i18n::text(Key::MenuZoom).into(),
        enabled,
        items: vec![
            radio_when(
                Action::ImageFit,
                menu_keys_in(i18n::text(Key::ZoomFit), &[Command::ImageResetView], scope),
                fit,
                enabled,
            ),
            radio_when(
                Action::ImageActualSize,
                menu_keys_in(
                    i18n::text(Key::ZoomActual),
                    &[Command::ImageToggleActualSize],
                    scope,
                ),
                actual,
                enabled,
            ),
            Entry::Separator,
            plain(
                Action::ImageZoomIn,
                menu_keys_in(
                    i18n::text(Key::ShortcutZoomIn),
                    &[Command::ImageZoom(1)],
                    scope,
                ),
                enabled,
                None,
            ),
            plain(
                Action::ImageZoomOut,
                menu_keys_in(
                    i18n::text(Key::ShortcutZoomOut),
                    &[Command::ImageZoom(-1)],
                    scope,
                ),
                enabled,
                None,
            ),
        ],
    }
}

/// What the Playback submenu starts with for a picture: the folder and the slideshow.
fn picture_playback(s: &MenuState, scope: KeyScope) -> Vec<Entry> {
    vec![
        plain(
            Action::PreviousFile,
            menu_keys_in(i18n::acc_previous(), &[Command::PreviousFile], scope),
            s.has_previous,
            None,
        ),
        plain(
            Action::NextFile,
            menu_keys_in(i18n::acc_next(), &[Command::NextFile], scope),
            s.has_next,
            None,
        ),
        toggle(
            Action::ToggleSlideshow,
            menu_keys_in(
                i18n::text(Key::Slideshow),
                &[Command::ToggleSlideshow],
                scope,
            ),
            s.slideshow,
            s.has_media && (s.slideshow || s.playlist_count > 1),
            None,
        ),
        Entry::Separator,
    ]
}

/// The choices of the "Sleep timer" submenu: what to wait for, then what to do at the end. An
/// action the system says it cannot do is not offered.
pub(crate) fn sleep_entries(sleep: &SleepMenu) -> Vec<Entry> {
    let mut items: Vec<Entry> = crate::series::sleep::LADDER
        .iter()
        .map(|setting| {
            radio(
                Action::SleepSetting(*setting),
                crate::series::sleep::setting_label(*setting),
                sleep.setting == *setting,
            )
        })
        .collect();
    items.push(Entry::Separator);
    items.extend(
        SleepAction::ALL
            .into_iter()
            .filter(|action| match action {
                SleepAction::Suspend => sleep.can_suspend,
                SleepAction::Shutdown => sleep.can_shutdown,
                SleepAction::Pause | SleepAction::Close => true,
            })
            .map(|action| {
                radio(
                    Action::SleepAction(action),
                    crate::series::sleep::action_label(action),
                    sleep.action == action,
                )
            }),
    );
    items
}

/// The "Series intro" submenu: mark where the opening starts and ends, or forget it.
fn intro_submenu(intro: &IntroMenu) -> Entry {
    let start = plain(
        Action::MarkIntroStart,
        menu_keys(i18n::text(Key::IntroMarkStart), &[Command::MarkIntro]),
        intro.can_mark,
        None,
    );
    let end_label = match intro.start_at {
        Some(at) => i18n::text_with(
            Key::IntroMarkEndFrom,
            &[(
                "time",
                &lanterna_core::common::time_format::format_clock(at),
            )],
        ),
        None => i18n::text(Key::IntroMarkEnd).to_string(),
    };
    let end = plain(
        Action::MarkIntroEnd,
        end_label,
        intro.can_mark && intro.start_at.is_some(),
        None,
    );
    let forget = plain(
        Action::ClearIntro,
        i18n::text(Key::IntroForget),
        intro.has_mark,
        None,
    );
    Entry::Submenu {
        label: i18n::text(Key::MenuIntro).to_string(),
        enabled: true,
        items: vec![start, end, Entry::Separator, forget],
    }
}

/// The "Sleep timer" submenu; while the timer runs its label says how long is left.
fn sleep_submenu(sleep: &SleepMenu) -> Entry {
    let title = i18n::text(Key::MenuSleepTimer);
    let label = if sleep.setting == SleepSetting::Off {
        menu_keys(title, &[Command::CycleSleepTimer])
    } else {
        let state = crate::series::sleep::setting_text(sleep.setting, sleep.minutes_left);
        menu_keys(
            &i18n::text_with(Key::MenuSleepTimerOn, &[("value", &state)]),
            &[Command::CycleSleepTimer],
        )
    };
    Entry::Submenu {
        label,
        enabled: true,
        items: sleep_entries(sleep),
    }
}

/// The audio delay line and its reset.
pub(super) fn audio_delay_items(delay: f64, enabled: bool) -> [Entry; 2] {
    let value = i18n::text_with(
        Key::MenuDelay,
        &[("value", &i18n::delay_ms(delay_millis(delay)))],
    );
    let keys = [Command::AudioDelay(-50), Command::AudioDelay(50)];
    [
        plain(Action::DelayValue, menu_keys(&value, &keys), false, None),
        plain(
            Action::ResetAudioDelay,
            i18n::reset_delay(),
            enabled && delay != 0.0,
            None,
        ),
    ]
}

/// The delay submenu of a subtitle: its title shows the delay (and the keys, for the primary one),
/// the entries move it earlier or later and reset it.
pub(super) fn subtitle_delay(delay: f64, secondary: bool, enabled: bool) -> Entry {
    let ms = delay_millis(delay);
    let label = i18n::text_with(Key::MenuDelay, &[("value", &i18n::delay_ms(ms))]);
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
                &[Command::SubtitleDelay(-100), Command::SubtitleDelay(100)],
            ),
            "100",
            Action::SubtitleDelay(-100),
            Action::SubtitleDelay(100),
            Action::ResetSubtitleDelay,
        )
    };
    let step = i18n::text_with(Key::DelayMs, &[("value", step)]);
    Entry::Submenu {
        label,
        enabled,
        items: vec![
            plain(
                earlier,
                i18n::text_with(Key::SubtitleEarlier, &[("value", &step)]),
                true,
                None,
            ),
            plain(
                later,
                i18n::text_with(Key::SubtitleLater, &[("value", &step)]),
                true,
                None,
            ),
            plain(reset, i18n::reset_delay(), ms != 0, None),
        ],
    }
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
        items.extend(s.recent.iter().take(10).map(|path| {
            plain(
                Action::OpenRecent(path.clone()),
                recent_name(path),
                true,
                None,
            )
        }));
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

/// The audio tracks as radio entries, or one greyed line when the file has none. Shared by the
/// context menu and the gear panel.
pub fn audio_track_entries(s: &MenuState) -> Vec<Entry> {
    if s.audio.is_empty() {
        return vec![plain(Action::Audio(0), i18n::menu_no_tracks(), false, None)];
    }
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

/// The second subtitle's choices: Off, the tracks other than the primary one, and the original of
/// a translation.
pub fn secondary_subtitle_track_entries(s: &MenuState, subtitles: bool) -> Vec<Entry> {
    let second = s.secondary;
    let mut items = vec![radio(
        Action::SecondarySubtitle(None),
        i18n::subtitles_none(),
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
        items.push(toggle(
            Action::ShowOriginalSubtitle(id),
            i18n::text(Key::SubtitleShowOriginal),
            second.current == Some(id),
            subtitles,
            None,
        ));
    }
    items
}

/// A second subtitle needs a track other than the primary one.
pub fn has_secondary_subtitles(s: &MenuState, subtitles: bool) -> bool {
    subtitles && s.subtitles.iter().any(|t| Some(t.id) != s.subtitle_current)
}

fn secondary_subtitles(s: &MenuState, subtitles: bool) -> Entry {
    let second = s.secondary;
    let mut items = secondary_subtitle_track_entries(s, subtitles);
    let enabled = second.current.is_some();
    let position = second.position.unwrap_or(SECONDARY_SUBTITLE_POSITION);
    items.extend([
        Entry::Separator,
        subtitle_delay(second.delay, true, enabled),
        Entry::Submenu {
            label: i18n::text_with(
                Key::SecondarySubtitlePosition,
                &[("value", &position.to_string())],
            ),
            enabled,
            items: vec![
                plain(
                    Action::SecondaryPosition(position.saturating_sub(5)),
                    i18n::text(Key::SubtitleHigher),
                    position > 0,
                    None,
                ),
                plain(
                    Action::SecondaryPosition((position + 5).min(SECONDARY_SUBTITLE_MAX_POSITION)),
                    i18n::text(Key::SubtitleLower),
                    position < SECONDARY_SUBTITLE_MAX_POSITION,
                    None,
                ),
                plain(
                    Action::SecondaryPosition(SECONDARY_SUBTITLE_POSITION),
                    i18n::text(Key::SubtitleResetPosition),
                    position != SECONDARY_SUBTITLE_POSITION,
                    None,
                ),
            ],
        },
    ]);
    Entry::Submenu {
        label: i18n::text(Key::SecondSubtitle).into(),
        enabled: has_secondary_subtitles(s, subtitles),
        items,
    }
}

/// The alignment entry: start (or cancel, with the percent), or undo once it is done.
fn sync_entry(s: &MenuState, subtitles: bool) -> Entry {
    let sync = s.subtitle_sync;
    if sync.undo {
        return plain(
            Action::UndoSubtitleSync,
            i18n::text(Key::SubtitleSyncUndo),
            subtitles,
            None,
        );
    }
    let label = match sync.progress {
        Some(percent) => i18n::text_with(
            Key::SubtitleSyncCancel,
            &[("percent", &percent.to_string())],
        ),
        None => i18n::text(Key::SubtitleSyncAudio).into(),
    };
    plain(
        Action::SubtitleSync,
        label,
        sync.progress.is_some() || (subtitles && sync.enabled),
        None,
    )
}

/// "Off" and the subtitle tracks as radio entries; `subtitles` is false when the file cannot show them.
pub fn subtitle_track_entries(s: &MenuState, subtitles: bool) -> Vec<Entry> {
    let mut entries = vec![radio_when(
        Action::Subtitle(None),
        i18n::subtitles_none(),
        s.subtitle_current.is_none(),
        subtitles,
    )];
    entries.extend(s.subtitles.iter().map(|t| {
        radio(
            Action::Subtitle(Some(t.id)),
            t.label.clone(),
            s.subtitle_current == Some(t.id),
        )
    }));
    entries
}

/// The playback speeds as radio entries.
pub fn speed_entries(s: &MenuState) -> Vec<Entry> {
    SPEEDS
        .iter()
        .map(|v| {
            radio(
                Action::Speed(*v),
                i18n::speed_label(*v),
                (s.speed - v).abs() < 0.005,
            )
        })
        .collect()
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
    let scope = KeyScope::for_state(s.has_media, s.profile, s.is_360);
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
    let mut playback = if s.profile.slideshow {
        picture_playback(s, scope)
    } else {
        Vec::new()
    };
    playback.extend([
        Entry::Submenu {
            label: i18n::menu_speed().into(),
            enabled: s.has_media && s.profile.speed,
            items: speeds,
        },
        Entry::Submenu {
            label: menu_keys(i18n::menu_repeat(), &[Command::CycleRepeat]),
            enabled: s.has_media,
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
    // A slideshow has no series and no sleep timer.
    if !s.profile.slideshow {
        playback.push(intro_submenu(&s.intro));
        playback.push(sleep_submenu(&s.sleep));
    }
    playback.push(toggle(
        Action::PhoneRemote,
        i18n::text(Key::RemoteMenu),
        s.remote_on,
        !s.pip,
        None,
    ));
    let rotate_label = if scope == KeyScope::Image {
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
            s.has_media && !s.pip,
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
    if s.profile.zoom_pan {
        video_items.insert(1, zoom_submenu(s, scope));
    }
    let has_video_menu = can.aspect
        || can.fill_screen
        || can.rotate
        || can.view360
        || can.log_colors
        || can.screenshot
        || (s.has_media && s.profile.zoom_pan);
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
            enabled: s.has_media,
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
    items.push(plain(
        Action::LoadLut,
        i18n::text(i18n::Key::MenuLogColorsLut),
        enabled,
        None,
    ));
    Entry::Submenu {
        label: i18n::text(i18n::Key::MenuLogColors).into(),
        enabled,
        items,
    }
}
