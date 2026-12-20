//! The skip button: following the chapters, the automatic skip and its undo.

use super::SkipShown;
use crate::app::App;
use crate::controls::osd::Osd;
use crate::series::prompts::SkipPill;
use crate::strings::{self, Key};
use lanterna_core::media::chapters::ChapterKind;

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

impl App {
    /// Follows the position through the chapters and keeps the prompt in step.
    pub(super) fn tick_skip(&mut self, now: u64) {
        self.series.skip.set_mode(self.settings.skip_intro);
        self.series.skip.set_paused(self.st.paused);
        let position = self.st.position;
        let before = self.series.skip.segment_at(position);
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
            (None, Some(_), Some(kind)) => {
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
        let label = match shown {
            SkipShown::Hidden => None,
            SkipShown::Offer(kind) => Some(skip_label(kind)),
            SkipShown::Undo(_) => Some(strings::text(Key::SkipUndo)),
        };
        if let Some(ui) = self.ui.as_mut() {
            ui.set_skip(label.map(|label| SkipPill::new(message, label)));
            self.needs_commit = true;
        }
        if appeared && let Some(label) = label {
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
        match self.series.skip.skip(self.st.position) {
            Some(target) => {
                self.seek_for_skip(target);
                self.show_skip(SkipShown::Hidden, None);
            }
            None => self.osd(Osd::Text(Key::SkipNothing)),
        }
    }
}
