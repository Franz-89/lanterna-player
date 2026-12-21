//! The fades of the controls, run from the frame clock.

use crate::app::state::Inner;
use crate::draw::anim::Target;
use adw::prelude::*;
use gtk::glib;
use std::rc::Rc;
use std::time::{Duration, Instant};

impl Inner {
    // ------------------------------------------------------------------ animation

    pub(crate) fn animate(self: &Rc<Self>, target: Target, to: f32, dur: Duration) {
        let from = self.layer.read(|m| match target {
            Target::Controls => m.controls_t,
            Target::Osd => m.osd_alpha,
            Target::Glyph => m.glyph_progress,
            Target::Panel => m.panel_t,
            Target::ViewReset => 0.0,
            Target::Hover(id) => m.bar.widget(id).map_or(0.0, |w| w.hover_t),
            Target::VolumeExpand => m.bar.volume_expand_t(),
        });
        {
            let mut s = self.s.borrow_mut();
            s.anim.start(target, from, to, dur, Instant::now());
            if !s.anim.is_active() || s.ticking {
                return;
            }
            s.ticking = true;
        }
        let weak = Rc::downgrade(self);
        self.layer
            .add_tick_callback(move |_, _| match weak.upgrade() {
                Some(inner) => inner.tick(),
                None => glib::ControlFlow::Break,
            });
    }

    fn tick(&self) -> glib::ControlFlow {
        let (values, active) = {
            let mut s = self.s.borrow_mut();
            let values = s.anim.tick(Instant::now());
            let active = s.anim.is_active();
            if !active {
                s.ticking = false;
            }
            (values, active)
        };
        let mut controls = false;
        let mut panel = false;
        let mut reset = None;
        self.layer.with(|m| {
            for (target, v) in values {
                match target {
                    Target::ViewReset => reset = Some(v),
                    Target::Controls => {
                        m.controls_t = v;
                        controls = true;
                    }
                    Target::Osd => m.osd_alpha = v,
                    Target::Glyph => m.glyph_progress = v,
                    Target::Panel => {
                        m.panel_t = v;
                        panel = true;
                    }
                    Target::Hover(id) => {
                        if let Some(w) = m.bar.widget_mut(id) {
                            w.hover_t = v;
                        }
                    }
                    Target::VolumeExpand => {
                        m.bar.set_volume_expand(v);
                    }
                }
            }
        });
        if let Some(t) = reset {
            self.apply_view_reset(t);
        }
        if controls {
            self.apply_controls();
            self.sync_subtitle_inset();
        }
        if panel {
            self.sync_panel_geometry();
            // Gone for good once it has slid out.
            if !self.s.borrow().panel_open {
                self.layer.with(|m| {
                    if m.panel_t <= 0.0 {
                        m.panel = None;
                    }
                });
            }
        }
        self.layer.queue_draw();
        if active {
            glib::ControlFlow::Continue
        } else {
            glib::ControlFlow::Break
        }
    }
}
