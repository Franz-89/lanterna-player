//! The audio and subtitle tracks, their delays and the second subtitle.

use super::text::Ctx;
use super::{Action, Entry, SUBTITLE_SIZES};
use crate::common::messages;
use crate::engine::player::{SECONDARY_SUBTITLE_MAX_POSITION, SECONDARY_SUBTITLE_POSITION};
use crate::input::{Command, Platform};
use crate::settings::choices::{DELAY_STEP_AUDIO_MS, DELAY_STEP_SUB_MS};

/// Milliseconds one step moves the delay of the second subtitle.
const SECONDARY_DELAY_STEP_MS: i64 = 50;

/// Percent one step moves the second subtitle.
const SECONDARY_POSITION_STEP: u8 = 5;

fn millis(seconds: f64) -> i64 {
    (seconds * 1000.0).round() as i64
}

/// The audio tracks, or one greyed line when the file has none.
pub(super) fn audio_tracks(c: &Ctx) -> Vec<Entry> {
    if c.s.audio.is_empty() {
        return vec![Entry::plain(
            Action::Audio(0),
            c.text("menu_no_tracks"),
            false,
        )];
    }
    c.s.audio
        .iter()
        .map(|t| {
            Entry::radio(
                Action::Audio(t.id),
                t.label.clone(),
                c.s.audio_current == Some(t.id),
            )
        })
        .collect()
}

/// What follows the tracks in the Audio menu.
pub(super) fn audio_options(c: &Ctx) -> Vec<Entry> {
    let ms = millis(c.s.audio_delay);
    let value = c.fill("menu_delay", "value", &c.say(|t| messages::delay_ms(t, ms)));
    let mut items = vec![
        Entry::plain(Action::DelayValue, value, false).with_keys(c.keys(&[
            Command::AudioDelay(-DELAY_STEP_AUDIO_MS),
            Command::AudioDelay(DELAY_STEP_AUDIO_MS),
        ])),
        Entry::plain(
            Action::ResetAudioDelay,
            c.text("reset_delay"),
            c.s.facts.has_media && !c.s.audio.is_empty() && ms != 0,
        ),
        Entry::submenu(c.text("menu_output_device"), true, output_devices(c)),
        Entry::check(
            Action::ToggleClearerDialogue,
            c.text("clearer_dialogue"),
            c.s.clearer_dialogue,
            true,
        )
        .with_keys(c.keys(&[Command::ToggleClearerDialogue])),
    ];
    if c.s.facts.passthrough {
        items.push(Entry::plain(
            Action::VolumePassthrough,
            c.text("volume_passthrough"),
            false,
        ));
    }
    items
}

/// The default of the system, then every device mpv lists (its own "auto" is the first choice already).
fn output_devices(c: &Ctx) -> Vec<Entry> {
    let chosen = c.s.audio_device.as_deref();
    let default = if c.platform == Platform::Linux {
        "output_device_default"
    } else {
        "windows_default"
    };
    let first = Entry::radio(
        Action::OutputDevice(None),
        c.text(default),
        chosen.is_none(),
    );
    let devices = c.s.audio_devices.iter().filter(|d| d.name != "auto");
    std::iter::once(first)
        .chain(devices.map(|d| {
            Entry::radio(
                Action::OutputDevice(Some(d.name.clone())),
                d.description.clone(),
                chosen == Some(d.name.as_str()),
            )
        }))
        .collect()
}

/// Off, then the subtitle tracks.
pub(super) fn subtitle_tracks(c: &Ctx) -> Vec<Entry> {
    let current = c.s.subtitle_current;
    let off = Entry::radio(
        Action::Subtitle(None),
        c.text("subtitles_none"),
        current.is_none(),
    );
    let tracks = c.s.subtitles.iter().map(|t| {
        Entry::radio(
            Action::Subtitle(Some(t.id)),
            t.label.clone(),
            current == Some(t.id),
        )
    });
    std::iter::once(off.when(c.can.subtitles))
        .chain(tracks)
        .collect()
}

/// Off, the tracks that are not the first subtitle and, for a translation, its original.
pub(super) fn secondary_tracks(c: &Ctx) -> Vec<Entry> {
    let second = c.s.secondary;
    let mut items = vec![Entry::radio(
        Action::SecondarySubtitle(None),
        c.text("subtitles_none"),
        second.current.is_none(),
    )];
    items.extend(
        c.s.subtitles
            .iter()
            .filter(|t| Some(t.id) != c.s.subtitle_current)
            .map(|t| {
                Entry::radio(
                    Action::SecondarySubtitle(Some(t.id)),
                    t.label.clone(),
                    second.current == Some(t.id),
                )
            }),
    );
    if let Some(id) = second.original {
        items.push(Entry::check(
            Action::ShowOriginalSubtitle(id),
            c.text("subtitle_show_original"),
            second.current == Some(id),
            c.can.subtitles,
        ));
    }
    items
}

/// A second subtitle needs a track other than the first one.
pub(super) fn has_secondary(c: &Ctx) -> bool {
    let first = c.s.subtitle_current;
    c.can.subtitles && c.s.subtitles.iter().any(|t| Some(t.id) != first)
}

/// The delay of a subtitle: the title shows it, the entries move it and set it back.
fn subtitle_delay(c: &Ctx, seconds: f64, secondary: bool, enabled: bool) -> Entry {
    let ms = millis(seconds);
    let title = c.fill("menu_delay", "value", &c.say(|t| messages::delay_ms(t, ms)));
    let (step, earlier, later, reset) = if secondary {
        let step = SECONDARY_DELAY_STEP_MS;
        (
            step,
            Action::SecondaryDelay(Some(-step)),
            Action::SecondaryDelay(Some(step)),
            Action::SecondaryDelay(None),
        )
    } else {
        let step = DELAY_STEP_SUB_MS;
        (
            step,
            Action::SubtitleDelay(-step),
            Action::SubtitleDelay(step),
            Action::ResetSubtitleDelay,
        )
    };
    let amount = c.fill("delay_ms", "value", &step.to_string());
    let items = vec![
        Entry::plain(earlier, c.fill("subtitle_earlier", "value", &amount), true),
        Entry::plain(later, c.fill("subtitle_later", "value", &amount), true),
        Entry::plain(reset, c.text("reset_delay"), ms != 0),
    ];
    let menu = Entry::submenu(title, enabled, items);
    if secondary {
        return menu;
    }
    menu.with_keys(c.keys(&[
        Command::SubtitleDelay(-DELAY_STEP_SUB_MS),
        Command::SubtitleDelay(DELAY_STEP_SUB_MS),
    ]))
}

/// The second subtitle: its track, its delay and its position.
fn secondary_menu(c: &Ctx) -> Entry {
    let second = c.s.secondary;
    let on = second.current.is_some();
    let position = second.position.unwrap_or(SECONDARY_SUBTITLE_POSITION);
    let lower = position
        .saturating_add(SECONDARY_POSITION_STEP)
        .min(SECONDARY_SUBTITLE_MAX_POSITION);
    let mut items = secondary_tracks(c);
    items.push(Entry::Separator);
    items.push(subtitle_delay(c, second.delay, true, on));
    items.push(Entry::submenu(
        c.fill(
            "secondary_subtitle_position",
            "value",
            &position.to_string(),
        ),
        on,
        vec![
            Entry::plain(
                Action::SecondaryPosition(position.saturating_sub(SECONDARY_POSITION_STEP)),
                c.text("subtitle_higher"),
                position > 0,
            ),
            Entry::plain(
                Action::SecondaryPosition(lower),
                c.text("subtitle_lower"),
                position < SECONDARY_SUBTITLE_MAX_POSITION,
            ),
            Entry::plain(
                Action::SecondaryPosition(SECONDARY_SUBTITLE_POSITION),
                c.text("subtitle_reset_position"),
                position != SECONDARY_SUBTITLE_POSITION,
            ),
        ],
    ));
    Entry::submenu(c.text("second_subtitle"), has_secondary(c), items)
}

/// Size, background and, while casting could print them, the choice to keep the style.
fn appearance(c: &Ctx) -> Entry {
    let sizes = SUBTITLE_SIZES
        .iter()
        .map(|(size, id)| {
            Entry::radio(
                Action::SubtitleSize(*size),
                c.text(id),
                *size == c.s.subtitle_size,
            )
        })
        .collect();
    let mut items = vec![
        Entry::submenu(c.text("subtitle_size"), true, sizes),
        Entry::check(
            Action::ToggleSubtitleBackground,
            c.text("subtitle_background"),
            c.s.subtitle_background,
            true,
        ),
    ];
    let style = c.s.sub_style;
    if style.shown {
        let id = if style.no_encoder {
            "menu_keep_sub_style_no_encoder"
        } else {
            "menu_keep_sub_style"
        };
        items.push(Entry::check(
            Action::ToggleKeepSubStyle,
            c.text(id),
            style.on && !style.no_encoder,
            !style.no_encoder,
        ));
    }
    Entry::submenu(c.text("subtitle_appearance"), true, items)
}

/// The alignment with the sound: start it, cancel it with its percent, or undo it once it is done.
fn sync(c: &Ctx) -> Entry {
    let sync = c.s.subtitle_sync;
    if sync.undo {
        return Entry::plain(
            Action::UndoSubtitleSync,
            c.text("subtitle_sync_undo"),
            c.can.subtitles,
        );
    }
    let label = match sync.progress {
        Some(percent) => c.fill("subtitle_sync_cancel", "percent", &percent.to_string()),
        None => c.text("subtitle_sync_audio"),
    };
    Entry::plain(
        Action::SubtitleSync,
        label,
        sync.progress.is_some() || (c.can.subtitles && sync.enabled),
    )
}

/// The Subtitles menu.
pub(super) fn subtitles_menu(c: &Ctx) -> Vec<Entry> {
    let mut items = subtitle_tracks(c);
    items.push(Entry::Separator);
    items.push(Entry::plain(
        Action::LoadSubtitles,
        c.text("load_subtitles"),
        c.can.subtitles,
    ));
    items.push(subtitle_delay(
        c,
        c.s.subtitle_delay,
        false,
        c.can.subtitles,
    ));
    items.push(appearance(c));
    items.push(secondary_menu(c));
    items.push(sync(c));
    items.extend(super::speech::entries(c));
    items
}
