//! The skip button: following the chapters, the automatic skip and its undo.

use super::{Effect, Facts, Notice, SeriesSession};
use crate::media::skip::{SkipShown, end_skip_yields_to_next, undo_yields_to_next};

impl<L: Copy + PartialEq> SeriesSession<L> {
    /// What the skip button shows.
    pub fn skip_shown(&self) -> SkipShown {
        self.skip_shown
    }

    /// The skip key, or the button: skips the chapter being played, or takes back an automatic skip.
    pub fn skip_now(&mut self, f: &Facts) -> Vec<Effect<L>> {
        // The file here is paused while a TV plays: a skip would only move it.
        if f.casting {
            self.notice(Notice::NothingToSkip);
            return self.take();
        }
        if matches!(self.skip_shown, SkipShown::Undo(_)) {
            if let Some(target) = self.skip.undo() {
                self.seek(target);
            }
            self.auto_kind = None;
            self.show_skip(SkipShown::Hidden, None);
            return self.take();
        }
        let target = if self.skip_yields(f) {
            None
        } else {
            self.skip.skip(f.position)
        };
        match target {
            Some(target) => {
                self.seek(target);
                self.show_skip(SkipShown::Hidden, None);
            }
            None => self.notice(Notice::NothingToSkip),
        }
        self.take()
    }

    /// The countdown owns the chapter being played, also when skipping is automatic.
    fn skip_yields(&self, f: &Facts) -> bool {
        self.skip.segment_at(f.position).is_some_and(|s| {
            let autoplay = self.autoplay_eligible(f);
            end_skip_yields_to_next(s, self.duration, self.next_shown, autoplay)
        })
    }

    pub(super) fn tick_skip(&mut self, f: &Facts) {
        self.skip.set_mode(f.skip_mode);
        self.skip.set_paused(f.paused);
        if self.skip_yields(f) {
            self.skip.hold(f.now_ms);
            self.show_skip(SkipShown::Hidden, None);
            return;
        }
        let before = self.skip.segment_at(f.position);
        let view = self.skip.update(f.position, f.now_ms);
        if let Some(target) = view.seek_to {
            self.auto_kind = before.map(|s| s.kind);
            self.seek(target);
        }
        let (shown, in_secs) = match (view.offer, view.undo_to, self.auto_kind) {
            (Some(segment), _, _) => (
                SkipShown::Offer(segment.kind),
                view.auto_in_ms.map(|ms| ms.div_ceil(1000)),
            ),
            (None, Some(_), Some(kind)) if !undo_yields_to_next(kind, self.next_shown) => {
                (SkipShown::Undo(kind), None)
            }
            _ => (SkipShown::Hidden, None),
        };
        self.show_skip(shown, in_secs);
    }

    pub(super) fn show_skip(&mut self, shown: SkipShown, auto_in_secs: Option<u64>) {
        if shown == self.skip_shown && auto_in_secs == self.skip_in_secs {
            return;
        }
        let appeared = self.skip_shown == SkipShown::Hidden;
        if shown != self.skip_shown {
            log::info!("skip: prompt {shown:?}");
        }
        self.skip_shown = shown;
        self.skip_in_secs = auto_in_secs;
        self.out.push(Effect::Skip {
            shown,
            auto_in_secs,
            appeared,
        });
    }

    fn seek(&mut self, target: f64) {
        if let Some(load) = self.load {
            log::info!("skip: seeking to {target:.1} s");
            self.out.push(Effect::Seek { load, target });
        }
    }
}
