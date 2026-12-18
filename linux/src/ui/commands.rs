//! Keyboard and wheel: the keys become commands ([`crate::input`]) and the commands act on the
//! player, the window and the controls, with the OSD messages of the Windows app.

use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib::translate::IntoGlib;
use gtk::{gdk, glib};
use lanterna_core::TrackKind;

use super::{Inner, theme};
use crate::input::{self, Command, Key, Mods};
use crate::{strings, util};

/// A GDK key as the toolkit-independent one of the input map; None for keys it does not know.
pub(super) fn to_key(key: gdk::Key, keycode: u32) -> Option<Key> {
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
        gdk::Key::F1 | gdk::Key::KP_F1 => Key::F1,
        gdk::Key::F10 => Key::F10,
        gdk::Key::F11 => Key::F11,
        gdk::Key::Menu => Key::Menu,
        gdk::Key::Print => Key::Print,
        other => {
            let c = other.to_unicode().filter(|c| !c.is_control())?;
            let c = if c.is_ascii() { c } else { latin_for(keycode)? };
            Key::Char(c.to_lowercase().next()?)
        }
    })
}

/// The Latin letter on the same hardware key, for layouts without Latin letters.
fn latin_for(keycode: u32) -> Option<char> {
    let keys = gdk::Display::default()?.map_keycode(keycode)?;
    let chars: Vec<Option<char>> = keys.iter().map(|(_, k)| k.to_unicode()).collect();
    input::first_latin(&chars)
}

fn mods_of(state: gdk::ModifierType) -> Mods {
    Mods {
        ctrl: state.contains(gdk::ModifierType::CONTROL_MASK),
        shift: state.contains(gdk::ModifierType::SHIFT_MASK),
        alt: state.contains(gdk::ModifierType::ALT_MASK),
    }
}

impl Inner {
    /// A key went down on the window. Returns whether it was used.
    pub(super) fn on_key(
        self: &Rc<Self>,
        key: gdk::Key,
        keycode: u32,
        state: gdk::ModifierType,
    ) -> glib::Propagation {
        // A menu or a text field that has the focus keeps its keys (Space, Enter, arrows, Esc).
        if self.s.borrow().popover_open || self.key_target_is_own() {
            return glib::Propagation::Proceed;
        }
        // Held keys repeat the press: remember which are down to tell the repeats from presses.
        let repeat = !self.s.borrow_mut().held.insert(key.to_lower().into_glib());
        // An open panel takes its keys first; the others keep their meaning.
        if self.panel_open() && self.panel_key(key, keycode, state, repeat) {
            self.activity();
            return glib::Propagation::Stop;
        }
        self.activity();
        if state.intersects(gdk::ModifierType::SUPER_MASK | gdk::ModifierType::META_MASK) {
            return glib::Propagation::Proceed;
        }
        let Some(k) = to_key(key, keycode) else {
            return glib::Propagation::Proceed;
        };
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
        let Some(cmd) = input::map_key(k, mods_of(state), focus_active) else {
            return glib::Propagation::Proceed;
        };
        if !wanted {
            match cmd {
                // The button of the empty state handles its own Space and Enter.
                Command::ActivateFocused => return glib::Propagation::Proceed,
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
        if repeat && !input::repeats(cmd) {
            return glib::Propagation::Stop;
        }
        // The view keys belong to 360 video: on a flat one they are not ours.
        if matches!(cmd, Command::LookStep { .. } | Command::ZoomView(_)) && !self.is_360() {
            return glib::Propagation::Proceed;
        }
        self.execute(cmd);
        glib::Propagation::Stop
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

    pub(super) fn on_key_released(&self, key: gdk::Key) {
        self.s.borrow_mut().held.remove(&key.to_lower().into_glib());
    }

    /// The window lost the focus: its key releases will not arrive.
    pub(super) fn forget_held_keys(&self) {
        self.s.borrow_mut().held.clear();
    }

    /// The wheel: `delta` in steps (a notch is 1, positive is down) is the volume.
    pub(super) fn on_wheel(self: &Rc<Self>, delta: f64) {
        self.activity();
        // Over an open panel the wheel scrolls it.
        if self.panel_wheel(delta) {
            return;
        }
        let steps = self.s.borrow_mut().wheel.push(delta);
        if steps != 0 {
            self.execute(Command::VolumeStep(-steps));
        }
    }

    pub(super) fn on_wheel_end(&self) {
        self.s.borrow_mut().wheel.reset();
    }

    pub(super) fn execute(self: &Rc<Self>, cmd: Command) {
        let wanted = self.s.borrow().wanted;
        if !wanted && !input::works_without_media(cmd) {
            return;
        }
        // While casting the transport commands go to the TV.
        if self.cast_command(cmd) {
            return;
        }
        let st = self.controller.state();
        let settings = self.controller.settings();
        match cmd {
            Command::TogglePause => self.controller.toggle_pause(),
            // In the compact window full screen is not offered: the key takes the window back.
            Command::ToggleFullscreen if crate::window::is_pip() => self.leave_pip(),
            Command::ToggleFullscreen => self.toggle_fullscreen(),
            // A cover has no picture to put in a small window, and nothing to take a picture of.
            Command::TogglePip if self.is_audio() => {}
            Command::TogglePip => self.toggle_pip(),
            Command::LeaveFullscreen => {
                if crate::window::is_pip() {
                    self.leave_pip();
                } else if self.s.borrow().focus.is_some() {
                    self.focus_clear();
                } else if self.window.is_fullscreen() {
                    self.window.unfullscreen();
                }
            }
            Command::SeekSecs(secs) => self.seek_by(secs),
            Command::SeekStep(d) => self.seek_by(f64::from(d) * f64::from(settings.seek_step_secs)),
            Command::FrameOrMinute(d) => {
                // Frames exist only in a video; a paused song seeks a minute, as on Windows.
                if st.paused && !self.is_audio() {
                    self.controller.frame_step(d > 0);
                    self.osd(
                        move || {
                            if d > 0 {
                                strings::frame_forward().to_owned()
                            } else {
                                strings::frame_back().to_owned()
                            }
                        },
                        theme::OSD_HOLD,
                    );
                } else {
                    self.seek_by(f64::from(d) * 60.0);
                }
            }
            Command::VolumeStep(d) => {
                let v = input::stepped_volume(st.volume, d, settings.volume_step);
                self.controller.set_volume(v);
                // Like Windows: the keys and the wheel unmute, dragging the slider does not.
                if d > 0 && st.muted && v > 0.0 {
                    self.controller.set_muted(false);
                }
                self.osd(move || strings::volume(v), theme::OSD_HOLD);
                self.sync_bar();
            }
            Command::ToggleMute => {
                self.controller.toggle_mute();
                let muted = self.controller.state().muted;
                self.osd(
                    move || {
                        if muted {
                            strings::muted().to_owned()
                        } else {
                            strings::unmuted().to_owned()
                        }
                    },
                    theme::OSD_HOLD,
                );
            }
            Command::SpeedStep(d) => self.set_speed(input::stepped_speed(st.speed, d)),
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
            Command::Screenshot if self.is_audio() => {}
            Command::Screenshot => self.screenshot(),
            Command::Quit => self.window.close(),
            Command::OpenSettings => self.toggle_settings(),
            Command::ShowMenu => self.popup_context_menu_from_keyboard(),
            Command::ShowShortcuts => self.toggle_shortcuts(),
            Command::LookStep { yaw, pitch } => {
                if self.is_360() {
                    self.look_step(yaw, pitch);
                }
            }
            Command::ZoomView(d) => {
                if self.is_360() {
                    self.zoom_steps(f64::from(d));
                }
            }
            Command::ResetView => self.reset_view(),
            Command::MoveFocus { backwards } => self.move_focus(backwards),
            Command::ActivateFocused => {
                let focus = self.s.borrow().focus;
                if let Some(id) = focus {
                    self.activate(id);
                }
            }
        }
    }

    pub(super) fn toggle_fullscreen(&self) {
        if self.window.is_fullscreen() {
            self.window.unfullscreen();
        } else {
            self.window.fullscreen();
        }
    }

    fn seek_by(self: &Rc<Self>, secs: f64) {
        self.controller.seek_relative(secs);
        self.osd(move || strings::seek_offset(secs), theme::OSD_HOLD);
    }

    fn set_speed(self: &Rc<Self>, speed: f64) {
        self.controller.set_speed(speed);
        self.osd(move || strings::speed(speed), theme::OSD_HOLD);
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
        let current = starts
            .iter()
            .rposition(|&start| start <= position + 0.05)
            .unwrap_or(0);
        let target = if delta > 0 {
            if current + 1 >= starts.len() {
                return;
            }
            current + 1
        } else if position - starts[current] > 3.0 {
            current
        } else {
            current.saturating_sub(1)
        };
        if delta > 0 {
            self.controller.next_chapter();
        } else {
            self.controller.previous_chapter();
        }
        let title = titles.get(target).map_or("", String::as_str);
        let title = title.to_owned();
        self.osd(move || strings::chapter(target, &title), theme::OSD_HOLD);
    }

    /// Whether there is a file to step to: always inside a folder when the folder repeats, as the
    /// playlist wraps round.
    pub(super) fn can_step_file(&self, forward: bool) -> bool {
        can_step(self.s.borrow().folder, self.controller.repeat(), forward)
    }

    fn step_file(self: &Rc<Self>, forward: bool) {
        if !self.can_step_file(forward) {
            self.osd(
                move || {
                    if forward {
                        strings::last_file().to_owned()
                    } else {
                        strings::first_file().to_owned()
                    }
                },
                theme::OSD_HOLD,
            );
        } else if forward {
            self.cast_leave_for_new_file();
            self.clear_ab_loop();
            self.s.borrow_mut().loading = true;
            self.controller.next_in_folder();
        } else {
            self.cast_leave_for_new_file();
            self.clear_ab_loop();
            self.s.borrow_mut().loading = true;
            self.controller.previous_in_folder();
        }
    }

    /// Off, then each subtitle track in turn, then off again.
    fn cycle_subtitles(self: &Rc<Self>) {
        let subs: Vec<_> = self
            .controller
            .tracks()
            .into_iter()
            .filter(|t| t.kind == TrackKind::Subtitle)
            .collect();
        if subs.is_empty() {
            self.osd(|| strings::no_subtitles().to_owned(), theme::OSD_HOLD);
            return;
        }
        let current = self.controller.state().subtitle_track;
        let position = current.and_then(|id| subs.iter().position(|t| t.id == id));
        let next = match position {
            None => Some(0),
            Some(i) if i + 1 < subs.len() => Some(i + 1),
            Some(_) => None,
        };
        let render: Box<dyn Fn() -> String> = match next {
            Some(i) => {
                let t = &subs[i];
                self.controller.select_subtitle(Some(t.id));
                self.s.borrow_mut().last_subtitle = Some(t.id);
                Box::new(super::track_osd(strings::subtitle_track, t))
            }
            None => {
                if current.is_some() {
                    self.s.borrow_mut().last_subtitle = current;
                }
                self.controller.select_subtitle(None);
                Box::new(|| strings::subtitles_off().to_owned())
            }
        };
        self.cast_tracks_changed();
        self.osd(render, theme::OSD_HOLD);
        self.sync_bar();
    }

    fn cycle_audio(self: &Rc<Self>) {
        let audio: Vec<_> = self
            .controller
            .tracks()
            .into_iter()
            .filter(|t| t.kind == TrackKind::Audio)
            .collect();
        if audio.is_empty() {
            self.osd(|| strings::no_audio_tracks().to_owned(), theme::OSD_HOLD);
            return;
        }
        let current = self
            .controller
            .state()
            .audio_track
            .and_then(|id| audio.iter().position(|t| t.id == id));
        let t = &audio[current.map_or(0, |i| (i + 1) % audio.len())];
        self.controller.select_audio(t.id);
        self.cast_tracks_changed();
        self.osd(super::track_osd(strings::audio_track, t), theme::OSD_HOLD);
    }

    /// Saves the current frame to Pictures/Lanterna; the OSD tells how it went when the player answers.
    fn screenshot(self: &Rc<Self>) {
        let Some(dir) = screenshots_dir() else {
            self.osd(
                || strings::screenshot_failed().to_owned(),
                theme::OSD_HOLD_ERROR,
            );
            return;
        };
        let title = self
            .s
            .borrow()
            .media_path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().into_owned());
        let base = util::sanitize_file_name(title.as_deref().unwrap_or_default());
        let base = if base.is_empty() {
            strings::app_name().to_string()
        } else {
            base
        };
        let stamp = glib::DateTime::now_local()
            .ok()
            .and_then(|t| t.format("%Y-%m-%d %H-%M-%S").ok())
            .map(|s| s.to_string());
        let stamp = stamp.unwrap_or_else(|| "now".to_string());
        // Two shots in one second must not overwrite each other.
        let mut path = dir.join(format!("{base} {stamp}.png"));
        let mut n = 2;
        while path.exists() {
            path = dir.join(format!("{base} {stamp} ({n}).png"));
            n += 1;
        }
        self.controller.screenshot(path);
    }

    // ------------------------------------------------------------------ keyboard focus

    /// Takes the focus ring off the control that has it.
    pub(super) fn focus_clear(&self) {
        let Some(id) = self.s.borrow_mut().focus.take() else {
            return;
        };
        self.layer.with(|m| {
            if let Some(w) = m.bar.widget_mut(id) {
                w.focused = false;
            }
        });
        self.layer.queue_draw();
    }

    /// Tab and Shift+Tab: the focus ring moves along the controls of the bar.
    fn move_focus(self: &Rc<Self>, backwards: bool) {
        // Keyboard navigation: the controls are described to a screen reader from now on.
        self.layer.start_a11y();
        let order = self.layer.read(|m| m.bar.focus_order());
        if order.is_empty() {
            return;
        }
        let current = self
            .s
            .borrow()
            .focus
            .and_then(|f| order.iter().position(|id| *id == f));
        let next = match (current, backwards) {
            (None, false) => 0,
            (None, true) => order.len() - 1,
            (Some(i), false) => (i + 1) % order.len(),
            (Some(i), true) => (i + order.len() - 1) % order.len(),
        };
        self.focus_clear();
        self.s.borrow_mut().focus = Some(order[next]);
        self.layer.with(|m| {
            if let Some(w) = m.bar.widget_mut(order[next]) {
                w.focused = true;
            }
        });
        self.layer.queue_draw();
    }
}

/// Pictures/Lanterna in the user's pictures folder (the XDG one, else `~/Pictures`).
fn screenshots_dir() -> Option<PathBuf> {
    let pictures = glib::user_special_dir(glib::UserDirectory::Pictures).or_else(|| {
        glib::home_dir()
            .exists()
            .then(|| glib::home_dir().join("Pictures"))
    })?;
    Some(pictures.join(strings::app_name()))
}

/// Whether a file can be stepped to from place `(index, count)` of the folder.
fn can_step(folder: Option<(usize, usize)>, repeat: lanterna_core::Repeat, forward: bool) -> bool {
    folder.is_some_and(|(i, n)| {
        repeat == lanterna_core::Repeat::Folder || if forward { i + 1 < n } else { i > 0 }
    })
}

#[cfg(test)]
mod step_tests {
    use super::can_step;
    use lanterna_core::Repeat;

    #[test]
    fn stepping_stops_at_the_ends_unless_the_folder_repeats() {
        assert!(!can_step(Some((2, 3)), Repeat::Off, true));
        assert!(!can_step(Some((0, 3)), Repeat::File, false));
        assert!(can_step(Some((1, 3)), Repeat::Off, true));
        assert!(can_step(Some((2, 3)), Repeat::Folder, true));
        assert!(can_step(Some((0, 3)), Repeat::Folder, false));
        assert!(!can_step(None, Repeat::Folder, true));
    }
}
