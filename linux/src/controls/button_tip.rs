//! The tooltips of the bar buttons and of the two times: they show once the pointer has rested on
//! the control for `BAR_TOOLTIP_DELAY`, as "Name (key)" when the action has a key. Port of
//! `tooltip_for_widget` and the timer in windows/src/controls/scrub.rs.

use crate::app::state::{Drag, Inner, alive};
use crate::controls::layer::Tooltip;
use crate::controls::layout::WidgetId;
use crate::i18n::{self, Key};
use crate::input::{self, Command};
use crate::theme;
use adw::prelude::*;
use gtk::glib;
use std::rc::Rc;

/// What the bar button `id` is called in its tooltip, with its key when it has one. `None` for the
/// controls that have no tooltip (the seek bar shows the time under the pointer instead).
pub(crate) fn tooltip_for_widget(
    id: WidgetId,
    view: &ButtonState,
    with_key: &dyn Fn(Command) -> Option<String>,
) -> Option<String> {
    let label_with_key = |label: &str, cmd: Command| match with_key(cmd) {
        Some(key) => i18n::text_with(Key::BarTooltipWithKey, &[("label", label), ("key", &key)]),
        None => label.to_string(),
    };
    Some(match id {
        WidgetId::Previous => label_with_key(i18n::acc_previous(), Command::PreviousFile),
        WidgetId::PlayPause => {
            let label = if view.ended {
                i18n::acc_replay()
            } else if view.paused {
                i18n::acc_play()
            } else {
                i18n::acc_pause()
            };
            label_with_key(label, Command::TogglePause)
        }
        WidgetId::Next => label_with_key(i18n::acc_next(), Command::NextFile),
        WidgetId::Mute => label_with_key(
            if view.muted {
                i18n::acc_unmute()
            } else {
                i18n::acc_mute()
            },
            Command::ToggleMute,
        ),
        WidgetId::Subtitles => {
            if view.has_subtitles {
                label_with_key(i18n::acc_subtitles(), Command::ToggleSubtitles)
            } else {
                i18n::subtitles_unavailable().to_string()
            }
        }
        WidgetId::Settings => i18n::settings_title().to_string(),
        WidgetId::Pip => label_with_key(i18n::picture_in_picture(), Command::TogglePip),
        WidgetId::Cast => i18n::text(Key::AccCast).to_string(),
        WidgetId::Fullscreen => label_with_key(
            if view.fullscreen {
                i18n::acc_windowed()
            } else {
                i18n::acc_fullscreen()
            },
            Command::ToggleFullscreen,
        ),
        WidgetId::Elapsed | WidgetId::Total => i18n::text(if view.show_remaining {
            Key::ShowElapsedTime
        } else {
            Key::ShowRemainingTime
        })
        .to_string(),
        WidgetId::Zoom => label_with_key(
            i18n::text(if view.image_zoomed {
                Key::ZoomFit
            } else {
                Key::ZoomActual
            }),
            Command::ImageToggleActualSize,
        ),
        WidgetId::Rotate => {
            label_with_key(i18n::text(Key::RotateClockwise), Command::RotateStep(1))
        }
        WidgetId::Motion => label_with_key(
            i18n::text(if view.motion {
                Key::MotionStop
            } else {
                Key::MotionPlay
            }),
            Command::ToggleMotion,
        ),
        WidgetId::Slideshow => label_with_key(
            i18n::text(if view.slideshow {
                Key::SlideshowStop
            } else {
                Key::SlideshowStart
            }),
            Command::ToggleSlideshow,
        ),
        WidgetId::Info => label_with_key(i18n::text(Key::ImageInfo), Command::ShowImageInfo),
        WidgetId::ResetView => label_with_key(i18n::text(Key::ResetView), Command::ModelResetView),
        WidgetId::Turntable => label_with_key(
            i18n::text(Key::ModelAutoRotate),
            Command::ModelToggleAutoRotate,
        ),
        WidgetId::Wireframe => label_with_key(
            i18n::text(Key::ModelWireframe),
            Command::ModelToggleWireframe,
        ),
        WidgetId::Restore => i18n::pip_restore().to_string(),
        WidgetId::Close => i18n::pip_close().to_string(),
        _ => return None,
    })
}

/// The player state a tooltip's wording depends on.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ButtonState {
    pub paused: bool,
    pub ended: bool,
    pub muted: bool,
    pub has_subtitles: bool,
    pub fullscreen: bool,
    pub show_remaining: bool,
    /// The picture is zoomed past Fit.
    pub image_zoomed: bool,
    /// The slideshow runs.
    pub slideshow: bool,
    /// The clip of a motion photo plays.
    pub motion: bool,
}

impl Inner {
    /// The tooltip text of `id` now (the volume shows its percentage).
    fn bar_tooltip_text(&self, id: WidgetId) -> Option<String> {
        let st = self.controller.state();
        let casting = self.cast_active();
        let tv = self.cast_bar_overrides();
        let muted = tv.as_ref().map_or(st.muted, |t| t.muted);
        if id == WidgetId::Volume {
            let volume = tv.as_ref().map_or(st.volume, |t| t.volume);
            let value = if muted { 0.0 } else { volume };
            return Some(format!("{value:.0} %"));
        }
        let view = ButtonState {
            paused: tv.as_ref().map_or(st.paused, |t| t.paused),
            ended: st.eof_reached && !casting,
            muted,
            has_subtitles: !self
                .tracks_of(lanterna_core::TrackKind::Subtitle)
                .is_empty(),
            fullscreen: self.window.is_fullscreen(),
            show_remaining: self.s.borrow().show_remaining,
            image_zoomed: self.image_view_state().is_some_and(|v| !v.fit),
            slideshow: st.slideshow,
            motion: st.motion,
        };
        let scope = input::KeyScope::for_state(self.s.borrow().wanted, self.profile());
        tooltip_for_widget(id, &view, &|cmd| input::tooltip_key(cmd, scope))
    }

    /// The control a tooltip may be going to describe: the one under the pointer, or a disabled one
    /// there. Nothing while a drag, a press, a menu or a panel has the pointer.
    fn bar_tooltip_wanted(&self) -> Option<WidgetId> {
        let (hot, mouse) = {
            let s = self.s.borrow();
            if !s.controls_visible
                || s.mouse.is_none()
                || s.drag != Drag::None
                || s.pressed.is_some()
                || s.popover_open
                || s.panel_open
                || s.hot == Some(WidgetId::Seek)
            {
                return None;
            }
            (s.hot, s.mouse)
        };
        let (bx, by) = mouse.map(|(x, y)| self.to_bar(x, y))?;
        hot.or_else(|| self.layer.read(|m| m.bar.disabled_hit(bx, by)))
            .filter(|id| self.bar_tooltip_text(*id).is_some())
    }

    /// Forgets the button the tooltip was for and stops its delay.
    pub(crate) fn reset_bar_tooltip(&self) {
        let mut s = self.s.borrow_mut();
        s.bar_tooltip_candidate = None;
        s.bar_tooltip_for = None;
        if let Some(timer) = s.bar_tooltip_timer.take() {
            timer.remove();
        }
    }

    /// Follows the pointer: a new candidate restarts the delay and takes the old tooltip away.
    pub(crate) fn sync_bar_tooltip(self: &Rc<Self>) {
        let candidate = self.bar_tooltip_wanted();
        {
            let mut s = self.s.borrow_mut();
            if candidate == s.bar_tooltip_candidate {
                return;
            }
            s.bar_tooltip_candidate = candidate;
            s.bar_tooltip_for = None;
            if let Some(timer) = s.bar_tooltip_timer.take() {
                timer.remove();
            }
        }
        if candidate.is_none() {
            return;
        }
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(theme::BAR_TOOLTIP_DELAY, move || {
            alive(&weak, |i| {
                {
                    let mut s = i.s.borrow_mut();
                    s.bar_tooltip_timer = None;
                    s.bar_tooltip_for = s.bar_tooltip_candidate;
                }
                i.update_tooltip();
            })
        });
        self.s.borrow_mut().bar_tooltip_timer = Some(id);
    }

    /// Shows the tooltip of the button whose delay has passed; false when there is none.
    pub(super) fn show_button_tooltip(self: &Rc<Self>) -> bool {
        let Some(id) = self
            .s
            .borrow()
            .bar_tooltip_for
            .filter(|_| self.bar_tooltip_wanted().is_some())
        else {
            return false;
        };
        let Some(text) = self.bar_tooltip_text(id) else {
            return false;
        };
        let (w, h) = (self.layer.width() as f32, self.layer.height() as f32);
        let anchor_x = self.layer.read(|m| {
            m.bar
                .widget(id)
                .filter(|widget| widget.visible)
                .map(|widget| m.bar_rect(w, h).x + widget.rect.center().0)
        });
        let Some(anchor_x) = anchor_x else {
            return false;
        };
        self.s.borrow_mut().tooltip_visible = true;
        self.layer.with(|m| {
            m.tooltip = Some(Tooltip {
                text,
                chapter: None,
                anchor_x,
                with_thumb: false,
                thumb: None,
                aspect: 1.0,
            });
        });
        self.layer.queue_draw();
        true
    }
}

#[cfg(test)]
mod tests;
