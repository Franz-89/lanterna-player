//! The skip button: following the chapters, the automatic skip and its undo.

use std::rc::Rc;

use adw::prelude::*;

use lanterna_core::media::chapters::{ChapterKind, SkipSegment};

use super::SkipShown;
use super::prompts::{Prompt, is_end};
use crate::app::state::Inner;
use crate::controls::layout::WidgetId;
use crate::i18n::{self, Key};
use crate::theme;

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
    /// Follows the position through the chapters and keeps the prompt in step.
    pub(super) fn tick_skip(self: &Rc<Self>, now: u64) {
        let mode = self.controller.settings().skip_intro;
        let st = self.controller.state();
        let autoplay = self.next_autoplay_eligible();
        let (before, next_shown, duration) = {
            let mut sr = self.series.borrow_mut();
            sr.skip.set_mode(mode);
            sr.skip.set_paused(st.paused);
            (sr.skip.segment_at(st.position), sr.next_shown, sr.duration)
        };
        // The countdown owns the end of the video, including when automatic skipping is enabled.
        if before.is_some_and(|s| end_skip_yields_to_next(s, duration, next_shown, autoplay)) {
            self.series.borrow_mut().skip.hold(now);
            self.show_skip(SkipShown::Hidden, None);
            return;
        }
        let (view, auto_kind) = {
            let mut sr = self.series.borrow_mut();
            let view = sr.skip.update(st.position, now);
            if view.seek_to.is_some() {
                sr.auto_kind = before.map(|s| s.kind);
            }
            (view, sr.auto_kind)
        };
        if let Some(target) = view.seek_to {
            self.seek_for_skip(target);
        }
        let (shown, message) = match (view.offer, view.undo_to, auto_kind) {
            (Some(segment), _, _) => (
                SkipShown::Offer(segment.kind),
                view.auto_in_ms.map(|ms| {
                    i18n::text_with(Key::SkipIn, &[("seconds", &ms.div_ceil(1000).to_string())])
                }),
            ),
            (None, Some(_), Some(kind)) if !undo_yields_to_next(kind, next_shown) => {
                (SkipShown::Undo(kind), Some(skipped_text(kind).to_string()))
            }
            _ => (SkipShown::Hidden, None),
        };
        self.show_skip(shown, message);
    }

    fn show_skip(self: &Rc<Self>, shown: SkipShown, message: Option<String>) {
        let appeared = {
            let mut sr = self.series.borrow_mut();
            if shown == sr.skip_shown && message == sr.skip_message {
                return;
            }
            let appeared = sr.skip_shown == SkipShown::Hidden && shown != SkipShown::Hidden;
            sr.skip_shown = shown;
            sr.skip_message.clone_from(&message);
            appeared
        };
        log::info!("skip: prompt {shown:?}");
        let prompt = skip_prompt(shown, message);
        let label = prompt.as_ref().map(|p| p.label.clone());
        self.set_prompt(WidgetId::Skip, prompt);
        if appeared && let Some(label) = label {
            self.layer
                .announce(&label, gtk::AccessibleAnnouncementPriority::Medium);
        }
    }

    fn seek_for_skip(self: &Rc<Self>, target: f64) {
        let Some(loaded_at) = self.series.borrow().loaded_at else {
            return;
        };
        log::info!("skip: seeking to {target:.1} s");
        self.controller.seek_loaded_file(loaded_at, target);
    }

    /// The skip key, or a click on the button: skip the chapter being played, or undo an automatic
    /// skip.
    pub(crate) fn skip_now(self: &Rc<Self>) {
        if self.cast_active() {
            return;
        }
        if matches!(self.series.borrow().skip_shown, SkipShown::Undo(_)) {
            let target = self.series.borrow_mut().skip.undo();
            if let Some(target) = target {
                self.seek_for_skip(target);
            }
            self.series.borrow_mut().auto_kind = None;
            self.show_skip(SkipShown::Hidden, None);
            return;
        }
        let position = self.controller.state().position;
        let autoplay = self.next_autoplay_eligible();
        let (yields, target) = {
            let mut sr = self.series.borrow_mut();
            let (duration, next_shown) = (sr.duration, sr.next_shown);
            let yields = sr
                .skip
                .segment_at(position)
                .is_some_and(|s| end_skip_yields_to_next(s, duration, next_shown, autoplay));
            let target = if yields { None } else { sr.skip.skip(position) };
            (yields, target)
        };
        match target {
            Some(target) if !yields => {
                self.seek_for_skip(target);
                self.show_skip(SkipShown::Hidden, None);
            }
            _ => self.osd(|| i18n::text(Key::SkipNothing).to_owned(), theme::OSD_HOLD),
        }
    }
}
