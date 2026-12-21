//! Keyboard and wheel: the keys become commands ([`crate::input`]) and the commands act on the
//! player, the window and the controls, with the OSD messages of the Windows app.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use adw::prelude::*;
use gtk::{gdk, glib};
use lanterna_core::TrackKind;
use lanterna_core::media::formats::screenshot_path;
use lanterna_core::media::tracks::next_track_id;

use crate::app::state::Inner;
use crate::controls::layout::WidgetId;
use crate::i18n;
use crate::input::{self, Command, Key, KeyScope, Mods};
use crate::theme;

/// A GDK key as the toolkit-independent one of the input map; None for keys it does not know.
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

/// Up and Down without Ctrl or Alt: the keys the empty state uses to move between its rows.
pub(crate) fn empty_state_owns_arrows(key: gdk::Key, state: gdk::ModifierType) -> bool {
    !state.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK)
        && matches!(
            key,
            gdk::Key::Up | gdk::Key::Down | gdk::Key::KP_Up | gdk::Key::KP_Down
        )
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
        if state.intersects(gdk::ModifierType::SUPER_MASK | gdk::ModifierType::META_MASK) {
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
        if wanted && let Some(id) = self.s.borrow().focus {
            let casting = self.cast_active();
            let current = self
                .cast_bar_overrides()
                .map_or_else(|| self.controller.state().volume, |t| t.volume);
            let max = crate::a11y::volume_max(casting);
            if let Some((v, unmute)) =
                input::volume_focus_key(id, k, mods_of(state), repeat, current, max)
            {
                self.set_volume_by_key(v, unmute, casting);
                return glib::Propagation::Stop;
            }
        }
        // The countdown of the next episode takes Esc and Enter before anything else.
        if wanted && self.next_prompt_key(k, mods_of(state), repeat) {
            return glib::Propagation::Stop;
        }
        let scope = KeyScope::for_state(wanted, self.profile(), self.is_360());
        let Some(cmd) = input::map_key(k, mods_of(state), focus_active, scope) else {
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

    /// Sets the volume from a key on the focused speaker or slider, like the keys and the wheel.
    pub(crate) fn set_volume_by_key(self: &Rc<Self>, v: f64, unmute: bool, casting: bool) {
        if casting {
            self.cast_set_volume(v);
        } else if self.passthrough_volume_notice() {
            return;
        } else {
            self.controller.set_volume(v);
            if unmute && v > 0.0 && self.controller.state().muted {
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
        if self.panel_wheel(delta) {
            return;
        }
        let mouse = self.s.borrow().mouse;
        let over_volume = mouse.is_some_and(|(x, y)| {
            matches!(self.hit(x, y), Some(WidgetId::Mute | WidgetId::Volume))
        });
        let target =
            input::wheel_target(self.is_360(), self.can_image_zoom_pan(), ctrl, over_volume);
        // A picture zooms in proportion to the scroll, in fractions of a notch too.
        if target == input::WheelTarget::ImageZoom {
            self.zoom_image_by_wheel(-delta);
            return;
        }
        let steps = self.s.borrow_mut().wheel.push(delta);
        if steps != 0 {
            match target {
                // Scrolling up (negative) zooms in.
                input::WheelTarget::Zoom => self.zoom_steps(f64::from(-steps)),
                input::WheelTarget::Volume => self.execute(Command::VolumeStep(-steps)),
                input::WheelTarget::ImageZoom => {}
            }
        }
    }

    pub(crate) fn on_wheel_end(&self) {
        self.s.borrow_mut().wheel.reset();
    }

    pub(crate) fn execute(self: &Rc<Self>, cmd: Command) {
        let wanted = self.s.borrow().wanted;
        if !wanted && !input::works_without_media(cmd) {
            return;
        }
        // What the open file does not offer does nothing and shows nothing.
        if wanted && !self.profile_allows(cmd) {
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
            Command::ToggleFullscreen if crate::pip::is_pip() => self.leave_pip(),
            Command::ToggleFullscreen => self.toggle_fullscreen(),
            Command::TogglePip if !self.profile().pip => {}
            Command::TogglePip => self.toggle_pip(),
            Command::LeaveFullscreen => {
                if crate::pip::is_pip() {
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
                if st.paused && self.profile().frame_step {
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
                } else {
                    self.seek_by(f64::from(d) * 60.0);
                }
            }
            Command::SeekPercent(n) => {
                let duration = self.view_duration();
                if duration > 0.0 {
                    let n = n.min(9);
                    let target = duration * f64::from(n) / 10.0;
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
                if st.paused && self.profile().frame_step {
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
            }
            Command::ToggleSubtitles => self.toggle_subtitles(),
            Command::SkipIntro => self.skip_now(),
            Command::MarkIntro => self.mark_intro(),
            Command::CycleSleepTimer => self.cycle_sleep_timer(),
            Command::VolumeStep(_) if self.passthrough_volume_notice() => {}
            Command::VolumeStep(d) => {
                let v = input::stepped_volume(st.volume, d, settings.volume_step);
                self.controller.set_volume(v);
                // Like Windows: the keys and the wheel unmute, dragging the slider does not.
                if d > 0 && st.muted && v > 0.0 {
                    self.controller.set_muted(false);
                }
                self.osd(move || i18n::volume(v), theme::OSD_HOLD);
                self.sync_bar();
            }
            Command::ToggleMute => self.toggle_mute_with_osd(),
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
            Command::OpenAddress => self.address_dialog(),
            Command::PasteAddress => self.paste_address(),
            Command::ShowStatistics => self.toggle_statistics(),
            Command::Screenshot if !self.profile().screenshot => {}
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
            Command::ToggleSlideshow => self.toggle_slideshow(),
            Command::ImageToggleActualSize => self.toggle_image_actual_size(),
            Command::ImageZoom(steps) => self.zoom_image_by_key(steps),
            Command::ImageResetView => self.reset_image_view(),
            Command::RotateStep(steps) => self.rotate_image_step(steps),
            Command::MoveFocus { backwards } => self.move_focus(backwards),
            Command::ActivateFocused => {
                let focus = self.s.borrow().focus;
                if let Some(id) = focus {
                    self.activate(id);
                }
            }
        }
    }

    /// Mutes or unmutes and says which of the two happened.
    pub(crate) fn toggle_mute_with_osd(self: &Rc<Self>) {
        // Turning a mute off is always allowed; turning it on is the receiver's business.
        let st = self.controller.state();
        if crate::controls::passthrough::mute_locked(
            st.audio_passthrough,
            self.cast_active(),
            st.muted,
        ) && self.passthrough_volume_notice()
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

    /// Whether the kind of the open file has what `cmd` works on.
    fn profile_allows(&self, cmd: Command) -> bool {
        let p = self.profile();
        match cmd {
            Command::TogglePause => p.play_pause,
            Command::SeekSecs(_)
            | Command::SeekStep(_)
            | Command::SeekPercent(_)
            | Command::NextChapter
            | Command::PreviousChapter => p.timeline,
            Command::VolumeStep(_)
            | Command::ToggleMute
            | Command::CycleAudio
            | Command::AudioDelay(_)
            | Command::ToggleClearerDialogue => p.volume,
            Command::SpeedStep(_) | Command::SpeedReset => p.speed,
            Command::SkipIntro | Command::MarkIntro => p.series,
            Command::CycleSleepTimer => !p.slideshow,
            Command::ToggleSubtitles | Command::CycleSubtitles | Command::SubtitleDelay(_) => {
                p.subtitles
            }
            Command::RepeatAb => p.ab_loop,
            Command::FrameStep(_) => p.frame_step,
            Command::ToggleSlideshow => p.slideshow,
            Command::ImageToggleActualSize | Command::ImageZoom(_) | Command::ImageResetView => {
                p.zoom_pan
            }
            Command::RotateStep(_) => p.rotate,
            _ => true,
        }
    }

    fn seek_by(self: &Rc<Self>, secs: f64) {
        if !self.profile().timeline {
            return;
        }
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

    /// Off, then each subtitle track in turn, then off again.
    fn cycle_subtitles(self: &Rc<Self>) {
        let subs = self.tracks_of(TrackKind::Subtitle);
        if subs.is_empty() {
            self.osd(|| i18n::no_subtitles().to_owned(), theme::OSD_HOLD);
            return;
        }
        let current = self.controller.state().subtitle_track;
        self.cancel_subtitle_sync(false);
        self.s.borrow_mut().last_secondary_subtitle = None;
        self.auto_user_chose_subtitle();
        let ids: Vec<i64> = subs.iter().map(|t| t.id).collect();
        let next =
            next_track_id(&ids, current, true).and_then(|id| subs.iter().find(|t| t.id == id));
        let render: Box<dyn Fn() -> String> = match next {
            Some(t) => {
                self.controller.select_subtitle(Some(t.id));
                self.s.borrow_mut().last_subtitle = Some(t.id);
                Box::new(crate::tracks::subtitles::track_osd(i18n::subtitle_track, t))
            }
            None => {
                if current.is_some() {
                    self.s.borrow_mut().last_subtitle = current;
                }
                self.controller.select_subtitle(None);
                Box::new(|| i18n::subtitles_off().to_owned())
            }
        };
        self.cast_tracks_changed();
        self.osd(render, theme::OSD_HOLD);
        self.sync_bar();
    }

    fn cycle_audio(self: &Rc<Self>) {
        let audio = self.tracks_of(TrackKind::Audio);
        if audio.is_empty() {
            self.osd(|| i18n::no_audio_tracks().to_owned(), theme::OSD_HOLD);
            return;
        }
        let ids: Vec<i64> = audio.iter().map(|t| t.id).collect();
        let next = next_track_id(&ids, self.controller.state().audio_track, false);
        let t = next
            .and_then(|id| audio.iter().find(|t| t.id == id))
            .unwrap_or(&audio[0]);
        self.cancel_subtitle_sync(false);
        self.controller.select_audio(t.id);
        self.cast_tracks_changed();
        self.osd(
            crate::tracks::subtitles::track_osd(i18n::audio_track, t),
            theme::OSD_HOLD,
        );
    }

    /// Saves the current frame to Pictures/Lanterna; the OSD tells how it went when the player answers.
    fn screenshot(self: &Rc<Self>) {
        let Some(dir) = screenshots_dir() else {
            self.osd_error(|| i18n::screenshot_failed().to_owned());
            return;
        };
        let title = self.s.borrow().media_path.as_ref().map(|p| {
            let name = lanterna_core::media::address::display_name(p);
            std::path::Path::new(&name)
                .file_stem()
                .map_or(name.clone(), |s| s.to_string_lossy().into_owned())
        });
        let stamp = glib::DateTime::now_local()
            .ok()
            .and_then(|t| t.format("%Y-%m-%d %H-%M-%S").ok())
            .map(|s| s.to_string())
            .unwrap_or_else(|| "now".to_string());
        // Two shots in one second get two names; the core keeps the name apart from the other.
        let path = screenshot_path(
            &dir,
            title.as_deref().unwrap_or_default(),
            i18n::app_name(),
            &stamp,
        );
        self.controller.screenshot(path);
    }

    // ------------------------------------------------------------------ keyboard focus

    /// Takes the focus ring off the control that has it.
    pub(crate) fn focus_clear(self: &Rc<Self>) {
        let Some(id) = self.s.borrow_mut().focus.take() else {
            return;
        };
        self.layer.with(|m| {
            if let Some(w) = m.bar.widget_mut(id) {
                w.focused = false;
            }
        });
        self.layer.queue_draw();
        self.sync_volume_expand();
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
        self.sync_volume_expand();
    }
}

/// Pictures/Lanterna in the user's pictures folder (the XDG one, else `~/Pictures`).
fn screenshots_dir() -> Option<PathBuf> {
    let pictures = glib::user_special_dir(glib::UserDirectory::Pictures).or_else(|| {
        glib::home_dir()
            .exists()
            .then(|| glib::home_dir().join("Pictures"))
    })?;
    Some(pictures.join(i18n::app_name()))
}
