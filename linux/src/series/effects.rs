//! What the session asks of the window: the two buttons, the notices, the seeks and the next file,
//! the volume fade, the pause and the close.

use std::rc::Rc;
use std::time::{Duration, Instant};

use adw::prelude::*;

use lanterna_core::media::chapters::ChapterKind;
use lanterna_core::media::series_session::{Effect, NextButton, Notice};
use lanterna_core::media::skip::SkipShown;

use super::prompts::{CountdownClock, Prompt};
use crate::app::state::Inner;
use crate::controls::layout::WidgetId;
use crate::i18n::{self, Key};

fn skip_label(kind: ChapterKind) -> &'static str {
    i18n::text(match kind {
        ChapterKind::Intro => Key::SkipIntro,
        ChapterKind::Recap => Key::SkipRecap,
        ChapterKind::Credits => Key::SkipCredits,
        ChapterKind::Preview => Key::SkipPreview,
    })
}

fn skipped_text(kind: ChapterKind) -> &'static str {
    i18n::text(match kind {
        ChapterKind::Intro => Key::SkippedIntro,
        ChapterKind::Recap => Key::SkippedRecap,
        ChapterKind::Credits => Key::SkippedCredits,
        ChapterKind::Preview => Key::SkippedPreview,
    })
}

pub(super) fn skip_prompt(shown: SkipShown, message: Option<String>) -> Option<Prompt> {
    let (kind, label) = match shown {
        SkipShown::Hidden => return None,
        SkipShown::Offer(kind) => (kind, skip_label(kind)),
        SkipShown::Undo(kind) => (kind, i18n::text(Key::SkipUndo)),
    };
    Some(Prompt::skip(kind, label, message))
}

impl Inner {
    /// Carries out what the session returned, in order. The session is not borrowed here: an effect
    /// may call back into it.
    pub(super) fn run_effects(self: &Rc<Self>, effects: Vec<Effect<Instant>>) {
        // Before the effects: a suspend finds the computer free to sleep.
        self.series_hold_awake();
        for effect in effects {
            match effect {
                Effect::Skip {
                    shown,
                    auto_in_secs,
                    appeared,
                } => self.show_skip(shown, auto_in_secs, appeared),
                Effect::Next(button) => self.show_next(button),
                Effect::Seek { load, target } => {
                    self.controller.seek_loaded_file(load, target);
                }
                Effect::PlayNext { load, at_end } => self.play_next(load, at_end),
                Effect::CastNext => {
                    self.cast_goes_on();
                }
                Effect::FadeGain(gain) => {
                    // Not `Controller::set_volume`: the user's volume is not touched. Another key
                    // than the user's volume, so a queued user change is never replaced by a beat.
                    self.controller
                        .run("sleep fade", Some("sleep fade"), move |p| {
                            p.set_fade_gain(gain)
                        });
                }
                Effect::Pause => {
                    self.controller.set_paused(true);
                }
                Effect::Close => self.window.close(),
                Effect::AskPower {
                    id,
                    action,
                    seconds,
                } => self.show_power_question(id, action, seconds),
                Effect::PowerSeconds { action, seconds } => self.power_seconds(action, seconds),
                Effect::ClosePower { id } => self.close_power_question(id),
                Effect::RunPower(action) => self.run_power_action(action),
                Effect::Notice(notice) => self.series_notice(notice),
            }
        }
    }

    /// Shows a message of the series features. It is rendered again when the language changes.
    pub(super) fn series_notice(self: &Rc<Self>, notice: Notice) {
        let severity = notice.severity();
        let hold = notice
            .hold_ms()
            .map_or_else(|| severity.hold(), Duration::from_millis);
        self.osd_as(severity, move || notice.text(&crate::input::text_of), hold);
    }

    fn show_skip(self: &Rc<Self>, shown: SkipShown, auto_in_secs: Option<u64>, appeared: bool) {
        let message = match shown {
            SkipShown::Hidden => None,
            SkipShown::Offer(_) => auto_in_secs
                .map(|secs| i18n::text_with(Key::SkipIn, &[("seconds", &secs.to_string())])),
            SkipShown::Undo(kind) => Some(skipped_text(kind).to_owned()),
        };
        let prompt = skip_prompt(shown, message);
        let label = prompt.as_ref().map(|p| p.label.clone());
        self.set_prompt(WidgetId::Skip, prompt);
        if appeared && let Some(label) = label {
            self.layer
                .announce(&label, gtk::AccessibleAnnouncementPriority::Medium);
        }
    }

    fn show_next(self: &Rc<Self>, button: Option<NextButton>) {
        let epoch = self.s.borrow().epoch;
        let prompt = button.as_ref().map(|b| {
            Prompt::next(
                i18n::text(Key::NextEpisodeButton),
                i18n::text_with(Key::NextEpisodeTitle, &[("episode", b.episode.as_str())]),
                CountdownClock::new(
                    b.remaining_ms,
                    epoch + Duration::from_millis(b.now_ms),
                    b.running,
                ),
            )
        });
        let appeared = button.as_ref().is_some_and(|b| b.appeared);
        if appeared && let Some(description) = prompt.as_ref().and_then(|p| p.description.clone()) {
            self.layer
                .announce(&description, gtk::AccessibleAnnouncementPriority::Medium);
        }
        let animating = prompt
            .as_ref()
            .and_then(|p| p.countdown)
            .is_some_and(|c| c.animating(Instant::now()));
        self.set_prompt(WidgetId::NextPlay, prompt);
        if animating {
            self.arm_countdown_anim();
        }
    }

    /// Starts the file after `load`, unless another file is open by then. `at_end`: the file ended,
    /// so its loop is over and the next one is on its way.
    fn play_next(self: &Rc<Self>, load: Instant, at_end: bool) {
        if at_end {
            // The loop belongs to the file that ended; the next one is on its way.
            self.clear_ab_loop();
            self.begin_loading();
        }
        self.controller.next_in_folder_playing_after(load);
    }
}
