//! Wires the window's event controllers (pointer, keys, scroll, drops) to the controls.

use crate::app::state::Inner;
use crate::app::state::alive;
use crate::controls::thumb;
use crate::dialogs::open;
use crate::empty_state::recent;
use crate::i18n;
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::Cell;
use std::rc::Rc;

/// Runs `f` on the controls if they are still alive.
/// Pixels of a smooth (touchpad) scroll that make one wheel step.
const SMOOTH_PIXELS_PER_STEP: f64 = 40.0;

/// A scroll in notches: a wheel notch is 1, smooth scrolling adds up in steps of
/// `SMOOTH_PIXELS_PER_STEP` pixels.
fn wheel_notches(controller: &gtk::EventControllerScroll, dy: f64) -> f64 {
    if controller.unit() == gdk::ScrollUnit::Wheel {
        dy
    } else {
        dy / SMOOTH_PIXELS_PER_STEP
    }
}

impl Inner {
    pub(crate) fn connect(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        // The controller keeps the controls alive (strong reference); everything else holds weak ones.
        self.controller.subscribe({
            let inner = self.clone();
            move |_, update| inner.on_update(update)
        });
        // Fullscreen and maximised both change what the bar and the audio window must show.
        let window_state_changed = {
            let weak = weak.clone();
            move || {
                alive(&weak, |i| {
                    i.audio_window_changed();
                    i.sync_bar();
                    i.apply_controls();
                })
            }
        };
        self.window.connect_fullscreened_notify({
            let changed = window_state_changed.clone();
            let weak = weak.clone();
            move |_| {
                // The gear panel does not follow the window into or out of full screen.
                alive(&weak, |i| i.close_gear());
                changed()
            }
        });
        self.window
            .connect_maximized_notify(move |_| window_state_changed());

        // The window changed size: the panel and the bar fit it again, and the subtitles keep their
        // place above the bar (the strip is in pixels of the new height).
        // A screen reader set the seek or volume slider.
        self.layer.connect_a11y_value({
            let weak = weak.clone();
            move |id, value| {
                let mut taken = false;
                alive(&weak, |i| taken = i.a11y_value(id, value));
                taken
            }
        });
        self.layer.connect_a11y_activate({
            let weak = weak.clone();
            move || {
                alive(&weak, |i| {
                    // The photo editor presses the part its keyboard is on.
                    if i.editing() {
                        i.edit_activate_focused();
                        return;
                    }
                    // An open panel has the keyboard; the bar behind it is not pressed.
                    if i.layer.read(|m| m.panel_open) {
                        return;
                    }
                    if i.transcript_activate_focused() {
                        return;
                    }
                    let focus = i.s.borrow().focus;
                    if let Some(id) = focus {
                        i.activate(id);
                    }
                })
            }
        });
        self.layer.connect_resized({
            let weak = weak.clone();
            move || {
                alive(&weak, |i| {
                    i.audio_resized();
                    i.sync_panel_geometry();
                    i.edit_geometry_changed();
                    i.sync_subtitle_inset();
                })
            }
        });

        thumb::set_sink({
            let weak = weak.clone();
            move |image| alive(&weak, |i| i.on_thumb(image))
        });

        // Pointer: hover, activity and the cursor. Capture phase, so the header bar and the video
        // both report to it.
        let motion = gtk::EventControllerMotion::new();
        motion.set_propagation_phase(gtk::PropagationPhase::Capture);
        motion.connect_enter({
            let weak = weak.clone();
            move |_, x, y| alive(&weak, |i| i.on_motion(x as f32, y as f32))
        });
        motion.connect_motion({
            let weak = weak.clone();
            move |_, x, y| alive(&weak, |i| i.on_motion(x as f32, y as f32))
        });
        motion.connect_leave({
            let weak = weak.clone();
            move |_| alive(&weak, |i| i.on_leave())
        });
        self.overlay.add_controller(motion);

        // Press, drag and release on the bar. Capture phase and claimed, so a click on a control
        // never reaches the video.
        let drag = gtk::GestureDrag::new();
        drag.set_button(gdk::BUTTON_PRIMARY);
        drag.set_propagation_phase(gtk::PropagationPhase::Capture);
        drag.connect_drag_begin({
            let weak = weak.clone();
            move |gesture, x, y| alive(&weak, |i| i.on_press(gesture, x as f32, y as f32))
        });
        drag.connect_drag_update({
            let weak = weak.clone();
            move |gesture, dx, dy| {
                alive(&weak, |i| {
                    if let Some((sx, sy)) = gesture.start_point() {
                        i.on_drag(gesture, sx as f32 + dx as f32, sy as f32 + dy as f32)
                    }
                })
            }
        });
        drag.connect_drag_end({
            let weak = weak.clone();
            move |gesture, dx, dy| {
                alive(&weak, |i| {
                    if let Some((sx, sy)) = gesture.start_point() {
                        i.on_release(sx as f32 + dx as f32, sy as f32 + dy as f32)
                    }
                })
            }
        });
        drag.connect_cancel({
            let weak = weak.clone();
            move |_, _| alive(&weak, |i| i.reset_press())
        });
        self.overlay.add_controller(drag);

        // The middle button moves a 3D model (Shift and the left button do too).
        let middle = gtk::GestureDrag::new();
        middle.set_button(gdk::BUTTON_MIDDLE);
        middle.set_propagation_phase(gtk::PropagationPhase::Capture);
        middle.connect_drag_begin({
            let weak = weak.clone();
            move |_, x, y| alive(&weak, |i| i.on_model_middle_press(x as f32, y as f32))
        });
        middle.connect_drag_update({
            let weak = weak.clone();
            move |gesture, dx, dy| {
                alive(&weak, |i| {
                    if let Some((sx, sy)) = gesture.start_point() {
                        i.model_drag_move(sx as f32 + dx as f32, sy as f32 + dy as f32)
                    }
                })
            }
        });
        middle.connect_drag_end({
            let weak = weak.clone();
            move |_, _, _| {
                alive(&weak, |i| {
                    i.end_model_drag();
                })
            }
        });
        middle.connect_cancel({
            let weak = weak.clone();
            move |_, _| {
                alive(&weak, |i| {
                    i.end_model_drag();
                })
            }
        });
        self.overlay.add_controller(middle);

        // A single click on the video toggles pause once the double-click time has passed.
        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        click.connect_pressed({
            let weak = weak.clone();
            move |_, presses, _, _| {
                alive(&weak, |i| {
                    // A new press: what the last drag left behind no longer counts (the first press
                    // after a compositor move may reach only this gesture, not the drag one).
                    i.s.borrow_mut().window_dragged = false;
                    if presses >= 2 {
                        i.cancel_click();
                    }
                })
            }
        });
        click.connect_released({
            let weak = weak.clone();
            move |_, presses, x, y| alive(&weak, |i| i.on_video_click(presses, x, y))
        });
        self.overlay.add_controller(click);

        // Every shortcut goes through the input map. Capture phase: the window sees the keys first,
        // and hands Tab, Space and Enter back to the button of the empty state.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed({
            let weak = weak.clone();
            move |_, key, keycode, state| {
                let mut result = glib::Propagation::Proceed;
                alive(&weak, |i| result = i.on_key(key, keycode, state));
                result
            }
        });
        keys.connect_key_released({
            let weak = weak.clone();
            move |_, _, keycode, _| alive(&weak, |i| i.on_key_released(keycode))
        });
        self.window.add_controller(keys);
        self.window.connect_is_active_notify({
            let weak = weak.clone();
            move |_| alive(&weak, |i| i.forget_held_keys())
        });

        // The wheel zooms a 360 video or is the volume; a touchpad's smooth scrolling adds up to steps.
        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        scroll.set_propagation_phase(gtk::PropagationPhase::Capture);
        scroll.connect_scroll({
            let weak = weak.clone();
            move |controller, _, dy| {
                let ctrl = controller
                    .current_event_state()
                    .contains(gdk::ModifierType::CONTROL_MASK);
                // One accumulator for both uses: a 360 video zooms, otherwise it is the volume.
                alive(&weak, |i| i.on_wheel(wheel_notches(controller, dy), ctrl));
                glib::Propagation::Stop
            }
        });
        scroll.connect_scroll_end({
            let weak = weak.clone();
            move |_| alive(&weak, |i| i.on_wheel_end())
        });
        self.overlay.add_controller(scroll);

        // A touchpad pinch zooms a 360 video.
        let pinch = gtk::GestureZoom::new();
        pinch.connect_begin({
            let weak = weak.clone();
            move |_, _| alive(&weak, |i| i.s.borrow_mut().pinch_last = 1.0)
        });
        pinch.connect_scale_changed({
            let weak = weak.clone();
            move |_, scale| alive(&weak, |i| i.on_pinch(scale))
        });
        self.overlay.add_controller(pinch);

        // The button of the empty state, and files dropped on the window.
        self.empty.set_on_open({
            let weak = weak.clone();
            move || alive(&weak, |i| i.open_dialog())
        });
        self.empty.set_on_convert({
            let weak = weak.clone();
            move || alive(&weak, |i| i.open_convert())
        });
        self.empty.set_on_open_recent({
            let weak = weak.clone();
            move |entry| {
                alive(&weak, |i| {
                    let resume = recent::resume_position(&entry);
                    i.controller.open_recent(entry.path.clone(), resume);
                })
            }
        });
        let drop = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        drop.set_types(&[gdk::FileList::static_type(), gio::File::static_type()]);
        // Over the panel that converts files the pointer says whether a drop would do anything.
        let at = Rc::new(Cell::new((0.0, 0.0)));
        let drag = {
            let (weak, at) = (weak.clone(), Rc::clone(&at));
            move |target: &gtk::DropTarget, x: f64, y: f64| {
                at.set((x, y));
                let mut action = gdk::DragAction::COPY;
                alive(&weak, |i| {
                    action = i.convert_drag(target.value(), x as f32, y as f32)
                });
                action
            }
        };
        drop.connect_enter(drag.clone());
        drop.connect_motion(drag.clone());
        // What is dragged is read after the drag came in: the pointer is told then, without waiting for it to move.
        drop.connect_value_notify(move |target| {
            if let Some(current) = target.current_drop().filter(|_| target.value().is_some()) {
                let (x, y) = at.get();
                let action = drag(target, x, y);
                current.status(action, action);
            }
        });
        self.convert_watch_drops(&drop);
        drop.connect_drop({
            let weak = weak.clone();
            move |_, value, x, y| {
                let (paths, count) = open::dropped_paths(value);
                let mut on_panel = false;
                alive(&weak, |i| {
                    on_panel = i.convert_drop(&paths, x as f32, y as f32)
                });
                if on_panel {
                    return true;
                }
                let picked = open::files_to_open(&paths);
                let accepted = !picked.is_empty();
                alive(&weak, |i| {
                    if accepted {
                        i.after_editor(move |i| i.controller.open_paths(picked));
                    } else if count > 0 {
                        // Something was dropped but it cannot be opened: a remote file.
                        i.osd_error(|| i18n::error_open().to_owned())
                    }
                });
                accepted
            }
        });
        self.overlay.add_controller(drop);
    }
}
