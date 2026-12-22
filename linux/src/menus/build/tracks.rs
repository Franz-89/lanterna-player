//! Audio and subtitle tracks, their delays and the playback speed.

use super::*;
use lanterna_core::settings::choices::{DELAY_STEP_AUDIO_MS, DELAY_STEP_SUB_MS};

use lanterna_core::engine::player::{SECONDARY_SUBTITLE_MAX_POSITION, SECONDARY_SUBTITLE_POSITION};

/// The audio delay line and its reset.
pub(crate) fn audio_delay_items(delay: f64, enabled: bool) -> [Entry; 2] {
    let value = i18n::text_with(
        Key::MenuDelay,
        &[("value", &i18n::delay_ms(delay_millis(delay)))],
    );
    let keys = [
        Command::AudioDelay(-DELAY_STEP_AUDIO_MS),
        Command::AudioDelay(DELAY_STEP_AUDIO_MS),
    ];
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
pub(crate) fn subtitle_delay(delay: f64, secondary: bool, enabled: bool) -> Entry {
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
                &[
                    Command::SubtitleDelay(-DELAY_STEP_SUB_MS),
                    Command::SubtitleDelay(DELAY_STEP_SUB_MS),
                ],
            ),
            "100",
            Action::SubtitleDelay(-DELAY_STEP_SUB_MS),
            Action::SubtitleDelay(DELAY_STEP_SUB_MS),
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

pub(super) fn secondary_subtitles(s: &MenuState, subtitles: bool) -> Entry {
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
pub(super) fn sync_entry(s: &MenuState, subtitles: bool) -> Entry {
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
