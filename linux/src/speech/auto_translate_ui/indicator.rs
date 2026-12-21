//! The working indicator of automatic translation.

use super::*;

impl Inner {
    // ------------------------------------------------------------------ indicator

    /// An automatic translation is on and the position is not translated yet.
    fn auto_working(&self) -> bool {
        let auto = self.auto.borrow();
        auto::feedback_active(auto.reached_translation, auto.file)
            && !auto::position_covered(&auto.covered, self.controller.state().position)
    }

    /// Shows or hides "Translating subtitles…" and runs its timer while it is on screen.
    pub(crate) fn sync_working(self: &Rc<Self>) {
        let show = {
            let s = self.s.borrow();
            s.wanted && s.loading == 0
        } && !self.is_audio()
            && !crate::pip::is_pip();
        // The alignment of the subtitles with the audio comes before the automatic translation.
        let text = if show {
            self.subtitle_sync_status().or_else(|| {
                self.auto_working()
                    .then(|| i18n::text(Key::TranslateWorking).to_string())
            })
        } else {
            None
        };
        let (w, h) = (self.layer.width() as f32, self.layer.height() as f32);
        let (changed, visible) = self.layer.with(|m| {
            let changed = m.set_working(text.as_deref());
            (changed, m.working_visible(m.content_width(w), h))
        });
        if changed {
            self.layer.queue_draw();
        }
        let start = {
            let mut auto = self.auto.borrow_mut();
            let start = visible && !auto.working_timer && !auto.shutting_down;
            if start {
                auto.working_timer = true;
            }
            start
        };
        if start {
            let weak = Rc::downgrade(self);
            glib::timeout_add_local(WORKING_INTERVAL, move || {
                let mut flow = glib::ControlFlow::Break;
                alive(&weak, |i| flow = i.on_working_tick());
                flow
            });
        }
    }

    /// The working pill is on screen.
    pub(crate) fn working_pill_visible(&self) -> bool {
        let (w, h) = (self.layer.width() as f32, self.layer.height() as f32);
        self.layer
            .read(|m| m.working_visible(m.content_width(w), h))
    }

    fn on_working_tick(self: &Rc<Self>) -> glib::ControlFlow {
        let (w, h) = (self.layer.width() as f32, self.layer.height() as f32);
        let visible = self.layer.with(|m| {
            m.tick_working();
            m.working_visible(m.content_width(w), h)
        });
        if visible && !self.auto.borrow().shutting_down {
            self.layer.queue_draw();
            glib::ControlFlow::Continue
        } else {
            self.auto.borrow_mut().working_timer = false;
            glib::ControlFlow::Break
        }
    }
}
