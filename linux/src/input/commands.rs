//! Keyboard and wheel: the keys become commands ([`crate::input`]) and the commands act on the
//! player, the window and the controls, with the OSD messages of the Windows app.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use adw::prelude::*;
use gtk::{gdk, glib};
use lanterna_core::TrackKind;
use lanterna_core::input::{
    Situation, VolumeControl, WheelTarget, percent_target, step_speed, volume_key, wheel_target,
};
use lanterna_core::media::formats::screenshot_path;
use lanterna_core::media::tracks::next_track_id;

use crate::app::state::Inner;
use crate::controls::layout::WidgetId;
use crate::i18n;
use crate::input::{self, Command, Key, KeyScope, Mods};
use crate::theme;

mod focus;
mod screenshot;
mod tracks;

/// A GDK key as the one of the core's keyboard table; None for keys it does not know.
pub(crate) fn to_key(key: gdk::Key, keycode: u32) -> Option<Key> {
    Some(match key {
        gdk::Key::space => Key::Space,
        gdk::Key::Return | gdk::Key::KP_Enter => Key::Enter,
        gdk::Key::Escape => Key::Escape,
        gdk::Key::Left | gdk::Key::KP_Left => Key::Left,
        gdk::Key::Right | gdk::Key::KP_Right => Key::Right,
        gdk::Key::Up | gdk::Key::KP_Up => Key::Up,
        gdk::Key::Down | gdk::Key::KP_Down => Key::Down,
        gdk::Key::BackSpace => Key::Backspace,
        gdk::Key::Page_Up | gdk::Key::KP_Page_Up => Key::PageUp,
        gdk::Key::Page_Down | gdk::Key::KP_Page_Down => Key::PageDown,
        gdk::Key::Tab | gdk::Key::ISO_Left_Tab => Key::Tab,
        gdk::Key::Home | gdk::Key::KP_Home => Key::Home,
        gdk::Key::End | gdk::Key::KP_End => Key::End,
        gdk::Key::F1 | gdk::Key::KP_F1 => Key::F(1),
        gdk::Key::F10 => Key::F(10),
        gdk::Key::F11 => Key::F(11),
        gdk::Key::Menu => Key::Menu,
        gdk::Key::Print => Key::Print,
        other => {
            let c = other.to_unicode().filter(|c| !c.is_control())?;
            let c = if c.is_ascii() { c } else { latin_for(keycode)? };
            Key::typed(c)
        }
    })
}

/// The Latin letter on the same hardware key, for layouts without Latin letters.
fn latin_for(keycode: u32) -> Option<char> {
    let keys = gdk::Display::default()?.map_keycode(keycode)?;
    let chars: Vec<Option<char>> = keys.iter().map(|(_, k)| k.to_unicode()).collect();
    input::first_latin(&chars)
}

pub(crate) fn mods_of(state: gdk::ModifierType) -> Mods {
    Mods {
        primary: state.contains(gdk::ModifierType::CONTROL_MASK),
        control: false,
        shift: state.contains(gdk::ModifierType::SHIFT_MASK),
        alt: state.contains(gdk::ModifierType::ALT_MASK),
    }
}

/// Up and Down without Ctrl or Alt: the keys the empty state uses to move between its rows.
pub(crate) fn empty_state_owns_arrows(key: gdk::Key, state: gdk::ModifierType) -> bool {
    !state.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK)
        && matches!(
            key,
            gdk::Key::Up | gdk::Key::Down | gdk::Key::KP_Up | gdk::Key::KP_Down
        )
}

/// The volume control `id` is, for the keys that move it while it has the keyboard focus.
fn volume_control(id: WidgetId) -> Option<VolumeControl> {
    match id {
        WidgetId::Mute => Some(VolumeControl::Mute),
        WidgetId::Volume => Some(VolumeControl::Slider),
        _ => None,
    }
}

impl Inner {
    /// A key went down on the window. Returns whether it was used.
    pub(crate) fn on_key(
        self: &Rc<Self>,
        key: gdk::Key,
        keycode: u32,
        state: gdk::ModifierType,
    ) -> glib::Propagation {
        // A menu or a text field that has the focus keeps its keys (Space, Enter, arrows, Esc).
        if self.s.borrow().popover_open || self.key_target_is_own() {
            return glib::Propagation::Proceed;
        }
        // A dialog is modal: a shortcut must not act behind it, even when a button has the focus.
        if self.dialog_blocks_keys() {
            return glib::Propagation::Proceed;
        }
        // Held keys repeat the press: remember which are down to tell the repeats from presses.
        // By the key itself: Shift turns Tab into ISO_Left_Tab, the physical key stays the same.
        let repeat = !self.s.borrow_mut().held.insert(keycode);
        // An open panel takes its keys first; the others keep their meaning.
        if self.panel_open() && self.panel_key(key, keycode, state, repeat) {
            self.activity();
            return glib::Propagation::Stop;
        }
        self.activity();
        let system_key =
            state.intersects(gdk::ModifierType::SUPER_MASK | gdk::ModifierType::META_MASK);
        let playing = self.s.borrow().wanted;
        // The countdown of the next episode takes Esc and Enter before anything else.
        if !system_key
            && playing
            && let Some(k) = to_key(key, keycode)
            && self.next_prompt_key(k, mods_of(state), repeat)
        {
            return glib::Propagation::Stop;
        }
        // The transcript panel takes the keys that move in it while its ring shows.
        if self.transcript_key(key, state, repeat) {
            return glib::Propagation::Stop;
        }
        if system_key {
            return glib::Propagation::Proceed;
        }
        let Some(k) = to_key(key, keycode) else {
            return glib::Propagation::Proceed;
        };
        // Up and Down walk the rows of the empty state when it has the keyboard focus: its own
        // handler needs them, not the volume.
        if !self.s.borrow().wanted
            && self.empty.is_shown()
            && self.empty.has_focus()
            && empty_state_owns_arrows(key, state)
        {
            return glib::Propagation::Proceed;
        }
        let (wanted, focus) = {
            let s = self.s.borrow();
            (s.wanted, s.focus.is_some())
        };
        // With nothing open the button of the empty state is the only control.
        let focus_active = if wanted {
            focus
        } else {
            self.empty.is_shown() && self.empty.has_focus()
        };
        // On the speaker or the volume slider the arrows (and, on the slider, Home, End and the
        // page keys) set the volume.
        let control = self.s.borrow().focus.and_then(volume_control);
        if wanted && let Some(control) = control {
            let casting = self.cast_active();
            let current = self
                .cast_bar_overrides()
                .map_or_else(|| self.controller.state().volume, |t| t.volume);
            let max = lanterna_core::volume_limit(casting);
            let step = self.controller.settings().volume_step;
            if let Some((v, unmute)) =
                volume_key(control, k, mods_of(state), repeat, current, step, max)
            {
                self.set_volume_by_key(v, unmute, casting);
                return glib::Propagation::Stop;
            }
        }
        let scope = KeyScope::for_state(wanted, self.profile());
        let Some(cmd) = input::map_key(k, mods_of(state), focus_active, scope) else {
            return glib::Propagation::Proceed;
        };
        if !wanted {
            match cmd {
                // The button of the empty state handles its own Space and Enter; a held key stops below, so it does not
                // press the button again (as after closing a panel that button opened).
                Command::ActivateFocused if !repeat => return glib::Propagation::Proceed,
                // The only control there is: Tab reaches it, with the ring (keyboard navigation).
                Command::MoveFocus { .. } => {
                    if self.empty.is_shown() {
                        self.window.set_focus_visible(true);
                        self.empty
                            .move_focus(matches!(cmd, Command::MoveFocus { backwards: true }));
                    }
                    return glib::Propagation::Stop;
                }
                _ => {}
            }
        }
        if repeat && !cmd.repeats() {
            return glib::Propagation::Stop;
        }
        // The view keys belong to 360 video and to 3D models: on a flat video they are not ours.
        let turns_model = matches!(cmd, Command::LookStep { .. }) && self.model_open();
        if matches!(cmd, Command::LookStep { .. } | Command::ZoomView(_))
            && !self.is_360()
            && !turns_model
        {
            return glib::Propagation::Proceed;
        }
        self.execute(cmd);
        glib::Propagation::Stop
    }

    /// Sets the volume from a key on the focused speaker or slider, like the keys and the wheel.
    pub(crate) fn set_volume_by_key(self: &Rc<Self>, v: f64, unmute: bool, casting: bool) {
        if casting {
            self.cast_set_volume(v);
        } else if self.passthrough_volume_notice() {
            return;
        } else {
            self.controller.set_volume(v);
            if lanterna_core::volume_unmutes(v, unmute) && self.controller.state().muted {
                self.controller.set_muted(false);
            }
            self.osd(move || i18n::volume(v), theme::OSD_HOLD);
        }
        self.sync_bar();
    }

    /// The focused widget takes text or lives in a popover: it handles the keys itself.
    fn key_target_is_own(&self) -> bool {
        let Some(w) = gtk::prelude::RootExt::focus(&self.window) else {
            return false;
        };
        w.is::<gtk::Editable>()
            || w.ancestor(gtk::Popover::static_type()).is_some()
            || w.is::<gtk::Popover>()
    }

    pub(crate) fn on_key_released(&self, keycode: u32) {
        self.s.borrow_mut().held.remove(&keycode);
    }

    /// The window lost the focus: its key releases will not arrive.
    pub(crate) fn forget_held_keys(&self) {
        self.s.borrow_mut().held.clear();
    }

    /// The wheel: `delta` in steps (a notch is 1, positive is down) zooms a picture or a 360 video,
    /// or is the volume.
    pub(crate) fn on_wheel(self: &Rc<Self>, delta: f64, ctrl: bool) {
        self.activity();
        // Over an open panel the wheel scrolls it.
        if self.panel_wheel(delta) || self.transcript_wheel(delta) {
            return;
        }
        let mouse = self.s.borrow().mouse;
        let over_volume = mouse.is_some_and(|(x, y)| {
            matches!(self.hit(x, y), Some(WidgetId::Mute | WidgetId::Volume))
        });
        let target = wheel_target(
            self.model_open(),
            self.is_360(),
            self.can_image_zoom_pan(),
            ctrl,
            over_volume,
        );
        // A 3D model zooms in proportion to the scroll, in fractions of a notch too.
        if target == WheelTarget::Model {
            self.model_zoom_wheel(delta);
            return;
        }
        // A picture zooms in proportion to the scroll, in fractions of a notch too.
        if target == WheelTarget::ImageZoom {
            self.zoom_image_by_wheel(-delta);
            return;
        }
        let steps = self.s.borrow_mut().wheel.push(delta);
        if steps != 0 {
            match target {
                // Scrolling up (negative) zooms in.
                WheelTarget::Zoom => self.zoom_steps(f64::from(-steps)),
                WheelTarget::Volume => self.execute(Command::VolumeStep(-steps)),
                WheelTarget::ImageZoom | WheelTarget::Model => {}
            }
        }
    }

    pub(crate) fn on_wheel_end(&self) {
        self.s.borrow_mut().wheel.reset();
    }

    /// Runs `cmd`, or what it means now ([`Command::resolve`]).
    pub(crate) fn execute(self: &Rc<Self>, cmd: Command) {
        let Some(cmd) = cmd.resolve(&self.situation()) else {
            return;
        };
        // While casting the transport commands go to the TV.
        if self.cast_command(cmd) {
            return;
        }
        let st = self.controller.state();
        let settings = self.controller.settings();
        match cmd {
            Command::TogglePause => self.controller.toggle_pause(),
            // In the compact window full screen is not offered: the key takes the window back.
            Command::ToggleFullscreen if crate::pip::is_pip() => self.leave_pip(),
            Command::ToggleFullscreen => self.toggle_fullscreen(),
            Command::TogglePip => self.toggle_pip(),
            Command::LeaveFullscreen => {
                if crate::pip::is_pip() {
                    self.leave_pip();
                } else if self.editing() {
                    self.toggle_photo_edit();
                } else if self.s.borrow().focus.is_some() {
                    self.focus_clear();
                } else if self.window.is_fullscreen() {
                    self.window.unfullscreen();
                }
            }
            Command::SeekSecs(secs) => self.seek_by(secs),
            Command::SeekStep(d) => self.seek_by(f64::from(d) * f64::from(settings.seek_step_secs)),
            // Resolved into a frame or a minute.
            Command::FrameOrMinute(_) => {}
            Command::SeekPercent(n) => {
                let duration = self.view_duration();
                if duration > 0.0 && self.commands_work() {
                    let n = n.min(9);
                    let target = percent_target(n, duration);
                    if self.cast_active() {
                        self.cast_seek_to(target);
                    } else {
                        self.controller.seek_exact(target);
                        self.s.borrow_mut().seek_shown = Some((target, Instant::now()));
                    }
                    self.osd(
                        move || {
                            i18n::seek_percent(n * 10, &crate::platform::util::fmt_time(target))
                        },
                        theme::OSD_HOLD,
                    );
                    self.sync_bar();
                }
            }
            Command::FrameStep(d) => {
                self.controller.frame_step(d > 0);
                self.osd(
                    move || {
                        if d > 0 {
                            i18n::frame_forward().to_owned()
                        } else {
                            i18n::frame_back().to_owned()
                        }
                    },
                    theme::OSD_HOLD,
                );
            }
            Command::ToggleSubtitles => self.toggle_subtitles(),
            Command::SkipIntro => self.skip_now(),
            Command::MarkIntro => self.mark_intro(),
            Command::CycleSleepTimer => self.cycle_sleep_timer(),
            Command::VolumeStep(_) if self.passthrough_volume_notice() => {}
            Command::VolumeStep(d) => {
                let change = lanterna_core::volume_change(
                    st.volume,
                    d,
                    settings.volume_step,
                    self.cast_active(),
                );
                let v = change.volume;
                self.controller.set_volume(v);
                if change.unmute && st.muted {
                    self.controller.set_muted(false);
                }
                self.osd(move || i18n::volume(v), theme::OSD_HOLD);
                self.sync_bar();
            }
            Command::ToggleMute => self.toggle_mute_with_osd(),
            Command::SpeedStep(d) => self.set_speed(step_speed(st.speed, d)),
            Command::SpeedReset => self.set_speed(1.0),
            Command::NextChapter => self.step_chapter(1, st.position),
            Command::PreviousChapter => self.step_chapter(-1, st.position),
            Command::NextFile => self.step_file(true),
            Command::PreviousFile => self.step_file(false),
            Command::CycleSubtitles => self.cycle_subtitles(),
            Command::CycleAudio => self.cycle_audio(),
            Command::SubtitleDelay(step) => self.change_delay(false, Some(step)),
            Command::AudioDelay(step) => self.change_delay(true, Some(step)),
            Command::ToggleClearerDialogue => self.toggle_clearer_dialogue(),
            Command::CycleRepeat => self.cycle_repeat(),
            Command::RepeatAb => self.cycle_ab_loop(),
            Command::ToggleFillScreen => self.toggle_fill_screen(),
            Command::ShowPlaylist => self.toggle_playlist(),
            Command::OpenFile => self.open_dialog(),
            Command::OpenAddress => self.address_dialog(),
            Command::PasteAddress => self.paste_address(),
            Command::ShowStatistics => self.toggle_statistics(),
            Command::Screenshot => self.screenshot(),
            Command::Quit | Command::CloseWindow => self.window.close(),
            Command::OpenSettings => self.toggle_settings(),
            Command::ShowMenu => self.popup_context_menu_from_keyboard(),
            Command::ShowShortcuts => self.toggle_shortcuts(),
            Command::LookStep { yaw, pitch } if self.model_open() => {
                self.model_look_step(yaw, pitch)
            }
            Command::LookStep { yaw, pitch } => self.look_step(yaw, pitch),
            Command::ZoomView(d) => self.zoom_steps(f64::from(d)),
            Command::ResetView => self.reset_view(),
            Command::ToggleSlideshow => self.toggle_slideshow(),
            Command::ImageToggleActualSize => self.toggle_image_actual_size(),
            Command::ImageZoom(steps) => self.zoom_image_by_key(steps),
            Command::ImageResetView => self.reset_image_view(),
            Command::RotateStep(steps) => self.rotate_image_step(steps),
            Command::ShowImageInfo => self.toggle_image_info(),
            Command::EditPicture => self.toggle_photo_edit(),
            Command::ToggleMotion => self.toggle_motion(),
            Command::ModelZoom(steps) => self.model_zoom_key(steps),
            Command::ModelResetView => self.model_reset_view(),
            Command::ToggleTurntable => self.model_toggle_auto_rotate(),
            Command::ToggleWireframe => self.model_toggle_wireframe(),
            Command::ToggleModelLayer(layer) => self.model_toggle_layer(layer),
            Command::MoveFocus { backwards } => self.move_focus(backwards),
            Command::ActivateFocused => {
                let focus = self.s.borrow().focus;
                if let Some(id) = focus {
                    self.activate(id);
                }
            }
        }
    }

    /// Where the user is in the file: on the TV while one plays it, since the player here waits, hidden. A TV that
    /// has not started yet counts as being where the player here was.
    pub(crate) fn watched_position(&self) -> f64 {
        self.cast_bar_overrides()
            .map_or_else(|| self.controller.state().position, |tv| tv.position)
    }

    /// What the player is doing, for the rules of the core.
    fn situation(&self) -> Situation {
        Situation {
            has_media: self.s.borrow().wanted,
            profile: self.profile(),
            is_360: self.is_360(),
            paused: self.controller.state().paused,
            casting: self.cast_active(),
            model_layers: self.model_layers_available(),
        }
    }

    /// Mutes or unmutes and says which of the two happened.
    pub(crate) fn toggle_mute_with_osd(self: &Rc<Self>) {
        // Turning a mute off is always allowed; turning it on is the receiver's business.
        let st = self.controller.state();
        if lanterna_core::mute_locked(st.audio_passthrough, self.cast_active(), st.muted)
            && self.passthrough_volume_notice()
        {
            return;
        }
        self.controller.toggle_mute();
        let muted = self.controller.state().muted;
        self.osd(
            move || {
                if muted {
                    i18n::muted().to_owned()
                } else {
                    i18n::unmuted().to_owned()
                }
            },
            theme::OSD_HOLD,
        );
    }

    pub(crate) fn toggle_fullscreen(&self) {
        if self.window.is_fullscreen() {
            self.window.unfullscreen();
        } else {
            self.window.fullscreen();
        }
    }

    fn seek_by(self: &Rc<Self>, secs: f64) {
        self.controller.seek_relative(secs);
        self.osd(move || i18n::seek_offset(secs), theme::OSD_HOLD);
    }

    pub(crate) fn set_speed(self: &Rc<Self>, speed: f64) {
        self.controller.set_speed(speed);
        self.osd(move || i18n::speed(speed), theme::OSD_HOLD);
    }

    /// Next or previous chapter; going back more than 3 s into one restarts it instead.
    fn step_chapter(self: &Rc<Self>, delta: i32, position: f64) {
        let (starts, titles) = {
            let s = self.s.borrow();
            (s.chapters.clone(), s.chapter_titles.clone())
        };
        if starts.is_empty() {
            return;
        }
        let Some(target) =
            lanterna_core::media::chapters::step_target(&starts, position, delta > 0)
        else {
            return;
        };
        if delta > 0 {
            self.controller.next_chapter();
        } else {
            self.controller.previous_chapter();
        }
        let title = titles.get(target).map_or("", String::as_str);
        let title = title.to_owned();
        self.osd(move || i18n::chapter(target, &title), theme::OSD_HOLD);
    }

    /// Whether there is a file to step to: always inside a folder when the folder repeats, as the
    /// playlist wraps round.
    pub(crate) fn can_step_file(&self, forward: bool) -> bool {
        lanterna_core::library::playlist::can_step(
            self.s.borrow().folder,
            forward,
            self.controller.repeat(),
        )
    }

    fn step_file(self: &Rc<Self>, forward: bool) {
        if !self.can_step_file(forward) {
            self.osd(
                move || {
                    if forward {
                        i18n::last_file().to_owned()
                    } else {
                        i18n::first_file().to_owned()
                    }
                },
                theme::OSD_HOLD,
            );
        } else if self.leave_editor_for(move |i| i.step_file(forward)) {
            // The editor closes first.
        } else if forward {
            self.clear_ab_loop();
            self.begin_loading();
            self.controller.next_in_folder();
        } else {
            self.clear_ab_loop();
            self.begin_loading();
            self.controller.previous_in_folder();
        }
    }
}
