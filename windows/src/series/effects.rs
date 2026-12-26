//! Carrying out what the session asks: seeks, steps to the next file, fades, pauses, the power question and
//! the notices, and drawing the two buttons.

use super::SkipShown;
use super::prompts::{CountdownClock, PromptButton};
use super::sleep::run_power;
use crate::app::App;
use crate::controls::osd::Osd;
use crate::draw::widgets::WidgetId;
use crate::input::text_of;
use crate::strings::{self, Key};
use lanterna_core::controls::notice::Severity;
use lanterna_core::media::chapters::ChapterKind;
use lanterna_core::media::series_session::{Effect, NextButton, Notice};
use std::time::{Duration, Instant};

fn skip_label(kind: ChapterKind) -> &'static str {
    strings::text(match kind {
        ChapterKind::Intro => Key::SkipIntro,
        ChapterKind::Recap => Key::SkipRecap,
        ChapterKind::Credits => Key::SkipCredits,
        ChapterKind::Preview => Key::SkipPreview,
    })
}

fn skipped_text(kind: ChapterKind) -> &'static str {
    strings::text(match kind {
        ChapterKind::Intro => Key::SkippedIntro,
        ChapterKind::Recap => Key::SkippedRecap,
        ChapterKind::Credits => Key::SkippedCredits,
        ChapterKind::Preview => Key::SkippedPreview,
    })
}

fn skip_button(shown: SkipShown, auto_in_secs: Option<u64>) -> Option<PromptButton> {
    let (kind, label, message) = match shown {
        SkipShown::Hidden => return None,
        SkipShown::Offer(kind) => {
            let message = auto_in_secs
                .map(|secs| strings::text_with(Key::SkipIn, &[("seconds", &secs.to_string())]));
            (kind, skip_label(kind), message)
        }
        SkipShown::Undo(kind) => (
            kind,
            strings::text(Key::SkipUndo),
            Some(skipped_text(kind).to_string()),
        ),
    };
    Some(PromptButton::skip(kind, label, message))
}

fn notice_osd(notice: Notice) -> Osd {
    let message = Osd::Message(notice.text(&text_of));
    match notice.severity() {
        Severity::Info => message,
        severity => Osd::Flagged(severity, Box::new(message)),
    }
}

impl App {
    pub(super) fn run_effects(&mut self, effects: Vec<Effect<Instant>>) {
        // Before the effects: a suspend finds the computer free to sleep.
        self.series_hold_awake();
        for effect in effects {
            self.run_effect(effect);
        }
    }

    fn run_effect(&mut self, effect: Effect<Instant>) {
        match effect {
            Effect::Skip {
                shown,
                auto_in_secs,
                appeared,
            } => self.show_skip(shown, auto_in_secs, appeared),
            Effect::Next(button) => self.show_next(button),
            Effect::Seek { load, target } => {
                log::info!("skip: seeking to {target:.1} s");
                self.recent_user_seeked();
                self.engine
                    .run("skip chapter", move |p| p.seek_loaded_file(load, target));
            }
            Effect::PlayNext { load, .. } => {
                if self.info.as_ref().is_some_and(|i| i.loaded_at == load) {
                    self.step_file(true, true);
                }
            }
            Effect::CastNext => {
                self.cast_goes_on();
            }
            Effect::FadeGain(gain) => {
                // Another key than the user's volume: a queued user change is never replaced by a beat.
                self.engine
                    .run_keyed("sleep fade", move |p| p.set_fade_gain(gain));
            }
            Effect::Pause => self.engine.run("sleep pause", |p| p.set_paused(true)),
            Effect::Close => self.request_close(),
            Effect::AskPower {
                id,
                action,
                seconds,
            } => self.ask_power(id, action, seconds),
            // The text of the open question is not updated; the notice shows the seconds.
            Effect::PowerSeconds { .. } => {}
            Effect::ClosePower { id } => self.close_power_dialog(id),
            Effect::RunPower(action) => {
                self.save_recent_progress_now();
                if let Some(player) = self.engine.player() {
                    player.save_resume_now();
                }
                self.save_settings();
                if let Err(e) = run_power(self.series.power.as_ref(), action) {
                    log::warn!("cannot {action:?}: {e}");
                    self.osd(notice_osd(Notice::PowerFailed));
                }
            }
            Effect::Notice(notice) => {
                let message = notice_osd(notice);
                match notice.hold_ms() {
                    Some(ms) => self.osd_for(message, Duration::from_millis(ms)),
                    None => self.osd(message),
                }
            }
        }
    }

    fn show_skip(&mut self, shown: SkipShown, auto_in_secs: Option<u64>, appeared: bool) {
        let button = skip_button(shown, auto_in_secs);
        let label = button.as_ref().map(|b| b.label);
        if let Some(ui) = self.ui.as_mut() {
            ui.set_skip(button);
            self.needs_commit = true;
        }
        self.focus_prompt_lost();
        if appeared
            && self.is_widget_activatable(WidgetId::Skip)
            && let Some(label) = label
        {
            self.uia_announce(label);
        }
        self.uia_sync_bar_events();
    }

    fn show_next(&mut self, button: Option<NextButton>) {
        let was_shown = self.ui.as_ref().is_some_and(|u| u.prompts.next.is_some());
        let next = button.as_ref().map(|b| {
            PromptButton::next(
                strings::text(Key::NextEpisodeButton),
                strings::text_with(Key::NextEpisodeTitle, &[("episode", &b.episode)]),
                CountdownClock::new(
                    b.remaining_ms,
                    self.epoch + Duration::from_millis(b.now_ms),
                    b.running,
                ),
            )
        });
        let is_shown = next.is_some();
        if button.as_ref().is_some_and(|b| b.appeared)
            && let Some(description) = next.as_ref().and_then(|b| b.description.as_deref())
        {
            self.uia_announce(description);
        }
        if let Some(ui) = self.ui.as_mut() {
            ui.set_next(next);
            self.needs_commit = true;
        }
        if self.next_countdown_animating() {
            self.arm_anim_timer();
        }
        if was_shown != is_shown {
            self.focus_prompt_lost();
            self.uia_sync_bar_events();
        }
    }

    /// A prompt that had the pointer or the press went away.
    fn focus_prompt_lost(&mut self) {
        let gone = |id: Option<WidgetId>| {
            id.is_some_and(|id| {
                id.is_prompt()
                    && self
                        .ui
                        .as_ref()
                        .is_none_or(|u| u.prompts.widget(id).is_none())
            })
        };
        if gone(self.hover) {
            self.hover = None;
        }
        if gone(self.pressed) {
            self.pressed = None;
        }
        if gone(self.focus) {
            self.reconcile_focus();
        }
        self.sync_bar_tooltip();
        self.update_tooltip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skip_button_keeps_its_action_and_message() {
        let intro = ChapterKind::Intro;
        let offer = skip_button(SkipShown::Offer(intro), Some(3)).unwrap();
        assert_eq!(offer.label, strings::text(Key::SkipIntro));
        assert_eq!(
            offer.message.as_deref(),
            Some(strings::text_with(Key::SkipIn, &[("seconds", "3")]).as_str())
        );
        let undo = skip_button(SkipShown::Undo(intro), None).unwrap();
        assert_eq!(undo.label, strings::text(Key::SkipUndo));
        assert_eq!(
            undo.message.as_deref(),
            Some(strings::text(Key::SkippedIntro))
        );
        assert!(skip_button(SkipShown::Hidden, None).is_none());
    }
}
