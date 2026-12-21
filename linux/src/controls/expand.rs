//! The volume slider that opens beside the speaker: on hover or keyboard focus after a short
//! animation, closing a moment after both leave (the numbers are the Windows ones).

use crate::app::state::{Drag, Inner, alive};
use crate::controls::layout::WidgetId;
use crate::controls::volume::{
    VolumeExpandState, VolumeExpandStep, decide_volume_expand, is_volume_expanded,
};
use crate::draw::anim::Target;
use crate::theme;
use adw::prelude::*;
use gtk::glib;
use std::rc::Rc;

impl Inner {
    /// The slider is open or about to be: the controls must not hide under it.
    pub(crate) fn volume_expanded(&self) -> bool {
        let t = self.layer.read(|m| m.bar.volume_expand_t());
        let state = self.s.borrow().volume_expand;
        is_volume_expanded(t, state.expand_wanted, state.collapse_armed)
    }

    /// Opens the slider while the pointer or the focus is on the speaker or the slider, and closes
    /// it after `VOLUME_COLLAPSE` once both have left.
    pub(crate) fn sync_volume_expand(self: &Rc<Self>) {
        if self.s.borrow().drag == Drag::Seek {
            return;
        }
        let (wanted, prev, visible) = {
            let s = self.s.borrow();
            let hovered = s.controls_visible
                && !s.panel_open
                && !s.popover_open
                && s.mouse.is_some_and(|(x, y)| {
                    let (bx, by) = self.to_bar(x, y);
                    matches!(s.hot, Some(WidgetId::Mute | WidgetId::Volume))
                        || self.layer.read(|m| m.bar.is_in_volume_zone(bx, by))
                });
            let focused = matches!(s.focus, Some(WidgetId::Mute | WidgetId::Volume));
            let wanted = s.controls_visible
                && s.wanted
                && !self.layer.read(|m| m.pip)
                && (hovered || focused || s.drag == Drag::Volume);
            (wanted, s.volume_expand, s.controls_visible)
        };
        let t = self.layer.read(|m| m.bar.volume_expand_t());
        let (next, step) = decide_volume_expand(prev, wanted, visible, t);
        self.s.borrow_mut().volume_expand = next;
        if prev.collapse_armed && !next.collapse_armed {
            self.drop_collapse_timer();
        }
        match step {
            VolumeExpandStep::None => {}
            VolumeExpandStep::StartExpand => {
                self.animate(Target::VolumeExpand, 1.0, theme::VOLUME_EXPAND);
            }
            VolumeExpandStep::CancelPendingExpand => {
                self.s.borrow_mut().anim.cancel(Target::VolumeExpand);
            }
            VolumeExpandStep::ArmCollapseTimer => {
                let weak = Rc::downgrade(self);
                let id = glib::timeout_add_local_once(theme::VOLUME_COLLAPSE, move || {
                    alive(&weak, |i| i.on_volume_collapse())
                });
                self.s.borrow_mut().volume_collapse_timer = Some(id);
            }
            VolumeExpandStep::CollapseNow => {
                self.animate(Target::VolumeExpand, 0.0, theme::VOLUME_EXPAND);
            }
        }
    }

    fn drop_collapse_timer(&self) {
        let timer = self.s.borrow_mut().volume_collapse_timer.take();
        if let Some(timer) = timer {
            timer.remove();
        }
    }

    fn on_volume_collapse(self: &Rc<Self>) {
        let (wanted, seeking) = {
            let mut s = self.s.borrow_mut();
            s.volume_collapse_timer = None;
            s.volume_expand.collapse_armed = false;
            (s.volume_expand.expand_wanted, s.drag == Drag::Seek)
        };
        if !wanted && !seeking {
            self.animate(Target::VolumeExpand, 0.0, theme::VOLUME_EXPAND);
            self.schedule_idle();
        }
    }

    /// A seek drag starts: the slider closes at once and nothing of it is pending.
    pub(crate) fn volume_expand_reset(&self) {
        self.s.borrow_mut().volume_expand = VolumeExpandState::default();
        self.drop_collapse_timer();
        self.s.borrow_mut().anim.cancel(Target::VolumeExpand);
        self.layer.with(|m| {
            m.bar.set_volume_expand(0.0);
        });
        self.layer.queue_draw();
    }
}
