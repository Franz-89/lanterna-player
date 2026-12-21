//! The skip button: following the chapters, the automatic skip and its undo.

use super::SkipShown;
use crate::app::App;
use crate::controls::osd::Osd;
use crate::series::prompts::{PromptButton, is_end};
use crate::strings::{self, Key};
use lanterna_core::media::chapters::{ChapterKind, SkipSegment};

/// Resolves end-prompt priority before offering or activating a skip: Next episode owns credits
/// and preview chapters at the end of the video whenever it is shown or autoplay is eligible,
/// including during the 500 ms chapter-detection lead and across multiple end-credits chapters.
pub(crate) fn end_skip_yields_to_next(
    segment: SkipSegment,
    duration: f64,
    next_shown: bool,
    autoplay_eligible: bool,
) -> bool {
    if !is_end(segment.kind) {
        return false;
    }
    if next_shown {
        return true;
    }
    autoplay_eligible && duration.is_finite() && duration > 0.0 && segment.start >= duration / 2.0
}

pub(crate) fn undo_yields_to_next(kind: ChapterKind, next_shown: bool) -> bool {
    is_end(kind) && next_shown
}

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

fn skip_button(shown: SkipShown, message: Option<String>) -> Option<PromptButton> {
    let (kind, label) = match shown {
        SkipShown::Hidden => return None,
        SkipShown::Offer(kind) => (kind, skip_label(kind)),
        SkipShown::Undo(kind) => (kind, strings::text(Key::SkipUndo)),
    };
    Some(PromptButton::skip(kind, label, message))
}

impl App {
    /// Follows the position through the chapters and keeps the prompt in step.
    pub(super) fn tick_skip(&mut self, now: u64) {
        self.series.skip.set_mode(self.settings.skip_intro);
        self.series.skip.set_paused(self.st.paused);
        let position = self.st.position;
        let duration = self.info.as_ref().map_or(0.0, |i| i.duration);
        let next_shown = self.series.next_shown;
        let autoplay = self.next_autoplay_eligible();
        let before = self.series.skip.segment_at(position);
        // The countdown owns the end of the video, including when automatic skipping is enabled.
        if before.is_some_and(|s| end_skip_yields_to_next(s, duration, next_shown, autoplay)) {
            self.series.skip.hold(now);
            self.show_skip(SkipShown::Hidden, None);
            return;
        }
        let view = self.series.skip.update(position, now);
        if let Some(target) = view.seek_to {
            self.series.auto_kind = before.map(|s| s.kind);
            self.seek_for_skip(target);
        }
        let (shown, message) = match (view.offer, view.undo_to, self.series.auto_kind) {
            (Some(segment), _, _) => (
                SkipShown::Offer(segment.kind),
                view.auto_in_ms.map(|ms| {
                    strings::text_with(Key::SkipIn, &[("seconds", &ms.div_ceil(1000).to_string())])
                }),
            ),
            (None, Some(_), Some(kind)) if !undo_yields_to_next(kind, next_shown) => {
                (SkipShown::Undo(kind), Some(skipped_text(kind).to_string()))
            }
            _ => (SkipShown::Hidden, None),
        };
        self.show_skip(shown, message);
    }

    fn show_skip(&mut self, shown: SkipShown, message: Option<String>) {
        if shown == self.series.skip_shown && message == self.series.skip_message {
            return;
        }
        let appeared = self.series.skip_shown == SkipShown::Hidden && shown != SkipShown::Hidden;
        self.series.skip_shown = shown;
        self.series.skip_message = message.clone();
        log::info!("skip: prompt {shown:?}");
        let button = skip_button(shown, message);
        let label = button.as_ref().map(|b| b.label);
        if let Some(ui) = self.ui.as_mut() {
            ui.set_skip(button);
            self.needs_commit = true;
        }
        self.focus_prompt_lost();
        if appeared
            && self.is_widget_activatable(crate::draw::widgets::WidgetId::Skip)
            && let Some(label) = label
        {
            self.uia_announce(label);
        }
        self.uia_sync_bar_events();
    }

    fn seek_for_skip(&mut self, target: f64) {
        let Some(loaded_at) = self.info.as_ref().map(|info| info.loaded_at) else {
            return;
        };
        log::info!("skip: seeking to {target:.1} s");
        self.recent_user_seeked();
        self.engine.run("skip chapter", move |p| {
            p.seek_loaded_file(loaded_at, target)
        });
    }

    /// The skip key, or a click on the button: skip the chapter being played, or undo an automatic
    /// skip.
    pub(crate) fn skip_now(&mut self) {
        if matches!(self.series.skip_shown, SkipShown::Undo(_)) {
            if let Some(target) = self.series.skip.undo() {
                self.seek_for_skip(target);
            }
            self.series.auto_kind = None;
            self.show_skip(SkipShown::Hidden, None);
            return;
        }
        let position = self.st.position;
        let duration = self.info.as_ref().map_or(0.0, |i| i.duration);
        if self.series.skip.segment_at(position).is_some_and(|s| {
            end_skip_yields_to_next(
                s,
                duration,
                self.series.next_shown,
                self.next_autoplay_eligible(),
            )
        }) {
            self.osd(Osd::Text(Key::SkipNothing));
            return;
        }
        match self.series.skip.skip(position) {
            Some(target) => {
                self.seek_for_skip(target);
                self.show_skip(SkipShown::Hidden, None);
            }
            None => self.osd(Osd::Text(Key::SkipNothing)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skip_button_keeps_its_action_and_message() {
        let intro = ChapterKind::Intro;
        let offer = skip_button(SkipShown::Offer(intro), Some("Skipping in 3 s".into())).unwrap();
        assert_eq!(offer.label, strings::text(Key::SkipIntro));
        assert_eq!(offer.message.as_deref(), Some("Skipping in 3 s"));
        let undo = skip_button(SkipShown::Undo(intro), Some(skipped_text(intro).into())).unwrap();
        assert_eq!(undo.label, strings::text(Key::SkipUndo));
        assert_eq!(
            undo.message.as_deref(),
            Some(strings::text(Key::SkippedIntro))
        );
        assert!(skip_button(SkipShown::Hidden, None).is_none());
    }

    #[test]
    fn end_skip_yields_to_eligible_autoplay_before_countdown_shows() {
        let credits = SkipSegment {
            kind: ChapterKind::Credits,
            start: 1300.0,
            end: 1400.0,
        };
        let preview = SkipSegment {
            kind: ChapterKind::Preview,
            start: 1350.0,
            end: 1400.0,
        };
        let intro = SkipSegment {
            kind: ChapterKind::Intro,
            start: 60.0,
            end: 150.0,
        };
        let early_credits = SkipSegment {
            kind: ChapterKind::Credits,
            start: 90.0,
            end: 180.0,
        };
        // Eligible autoplay suppresses credits and preview in the second half even before next_shown.
        assert!(end_skip_yields_to_next(credits, 1400.0, false, true));
        assert!(end_skip_yields_to_next(preview, 1400.0, false, true));
        assert!(end_skip_yields_to_next(credits, 1400.0, true, true));
        // Cancelling or disabling autoplay lets the end skip appear.
        assert!(!end_skip_yields_to_next(credits, 1400.0, false, false));
        assert!(!end_skip_yields_to_next(preview, 1400.0, false, false));
        // Start skips and first-half credits songs do not yield before Next is shown.
        assert!(!end_skip_yields_to_next(intro, 1400.0, true, true));
        assert!(!end_skip_yields_to_next(early_credits, 1400.0, false, true));
        assert!(undo_yields_to_next(ChapterKind::Credits, true));
        assert!(!undo_yields_to_next(ChapterKind::Intro, true));
    }
}
