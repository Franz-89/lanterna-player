//! Running player commands.

use crate::app::App;
use crate::app::WM_FILE_PICKED;
use crate::controls::osd::Osd;
use crate::dialogs::{self, PickKind};
use crate::input::{self, Command};
use crate::platform::util::fmt_time;
use crate::strings::{self, Key};
use lanterna_core::SeekPrecision;
use lanterna_core::media::profile::KeyScope;

/// What a command of the Image scope does to a picture shown as a 360 view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ViewInstead {
    /// Zoom the view by this many steps (the step of the 360 keys).
    Zoom(i32),
    /// Back to the first view: Fit, Actual size and the turns.
    Reset,
}

/// The effect `cmd` has on the view of a picture shown as a sphere, `None` for the commands that
/// work as on any picture.
pub(crate) fn view_instead(cmd: Command) -> Option<ViewInstead> {
    match cmd {
        Command::ImageZoom(steps) => Some(ViewInstead::Zoom(steps)),
        Command::ImageToggleActualSize | Command::ImageResetView | Command::RotateStep(_) => {
            Some(ViewInstead::Reset)
        }
        _ => None,
    }
}

impl App {
    pub fn execute(&mut self, cmd: Command) {
        let works_without_media = matches!(
            cmd,
            Command::ToggleFullscreen
                | Command::LeaveFullscreen
                | Command::OpenFile
                | Command::OpenAddress
                | Command::PasteAddress
                | Command::Quit
                | Command::VolumeStep(_)
                | Command::ToggleMute
                | Command::OpenSettings
                | Command::ShowShortcuts
                | Command::ShowMenu
                | Command::ToggleClearerDialogue
                | Command::CycleSleepTimer
                | Command::MoveFocus { .. }
                | Command::ActivateFocused
        );
        if !works_without_media && !self.has_media {
            return;
        }
        if self.model_command(cmd) {
            return;
        }
        if self.on_view_instead(cmd) {
            return;
        }
        // While casting the transport commands go to the TV.
        if self.cast_command(&cmd) {
            return;
        }
        match cmd {
            Command::TogglePause => {
                if self.profile.play_pause {
                    self.engine.run("toggle pause", |p| p.toggle_pause());
                }
            }
            Command::ToggleFullscreen => {
                if self.win.is_pip() {
                    self.leave_pip();
                } else {
                    self.toggle_fullscreen();
                }
            }
            Command::LeaveFullscreen => {
                if self.settings_open {
                    self.close_settings();
                } else if self.win.is_pip() {
                    self.leave_pip();
                } else if self.focus.is_some() {
                    self.focus_clear();
                } else if self.win.fullscreen {
                    self.toggle_fullscreen();
                }
            }
            Command::ShowMenu => self.request_menu_at_keyboard_spot(),
            Command::OpenSettings => self.toggle_settings(),
            Command::ShowShortcuts => self.toggle_shortcuts(),
            Command::TogglePip => self.toggle_pip(),
            Command::SeekSecs(s) => self.seek_relative(s),
            Command::SeekStep(d) => {
                self.seek_relative(f64::from(d) * f64::from(self.settings.seek_step_secs))
            }
            Command::SeekPercent(n) => {
                if !self.profile.timeline {
                    return;
                }
                let dur = self.view_duration();
                if dur > 0.0 && self.commands_work() {
                    let target = dur * f64::from(n.min(9)) / 10.0;
                    if self.seek_to(target, SeekPrecision::Exact) {
                        self.osd(Osd::Message(strings::seek_percent(
                            n.min(9) * 10,
                            &fmt_time(target),
                        )));
                    }
                }
            }
            Command::FrameOrMinute(d) => {
                if self.st.paused {
                    if !self.profile.frame_step {
                        self.seek_relative(f64::from(d) * 60.0);
                    } else if d > 0 {
                        self.engine.run("frame step", |p| p.frame_step());
                        self.osd(Key::FrameForward);
                    } else {
                        self.engine.run("frame back step", |p| p.frame_back_step());
                        self.osd(Key::FrameBack);
                    }
                } else {
                    self.seek_relative(f64::from(d) * 60.0);
                }
            }
            Command::FrameStep(d) => {
                if self.st.paused && self.profile.frame_step {
                    if d > 0 {
                        self.engine.run("frame step", |p| p.frame_step());
                        self.osd(Key::FrameForward);
                    } else {
                        self.engine.run("frame back step", |p| p.frame_back_step());
                        self.osd(Key::FrameBack);
                    }
                }
            }
            Command::VolumeStep(d) => {
                if !self.profile.volume {
                    return;
                }
                let v = lanterna_core::step_volume(
                    self.st.volume,
                    d,
                    self.settings.volume_step,
                    lanterna_core::volume_limit(self.cast_active()),
                );
                self.set_volume(v, d > 0);
            }
            Command::ToggleMute => {
                if !self.profile.volume {
                    return;
                }
                if self.passthrough_volume_notice() {
                    return;
                }
                let muted = !self.st.muted;
                self.st.muted = muted;
                self.engine.run("mute", move |p| p.set_muted(muted));
                self.sync_bar();
                self.osd(if muted { Key::Muted } else { Key::Unmuted });
            }
            Command::SpeedStep(d) => {
                if self.profile.speed {
                    self.set_speed(input::stepped_speed(self.st.speed, d));
                }
            }
            Command::SpeedReset => {
                if self.profile.speed {
                    self.set_speed(1.0);
                }
            }
            Command::NextChapter => {
                if self.profile.timeline {
                    self.step_chapter(1);
                }
            }
            Command::PreviousChapter => {
                if self.profile.timeline {
                    self.step_chapter(-1);
                }
            }
            Command::SkipIntro => {
                if self.profile.series {
                    self.skip_now();
                }
            }
            Command::MarkIntro => {
                if self.profile.series {
                    self.mark_intro();
                }
            }
            Command::CycleSleepTimer => {
                if self.profile.sleep_timer {
                    self.cycle_sleep_timer();
                }
            }
            Command::NextFile => self.step_file(true, false),
            Command::PreviousFile => self.step_file(false, false),
            Command::ToggleSubtitles => {
                if self.profile.subtitles {
                    self.toggle_subtitles();
                }
            }
            Command::CycleSubtitles => {
                if self.profile.subtitles {
                    self.cycle_subtitles();
                }
            }
            Command::CycleAudio => {
                if self.profile.volume {
                    self.cycle_audio();
                }
            }
            Command::SubtitleDelay(step) => {
                if self.profile.subtitles {
                    self.change_delay(false, Some(step));
                }
            }
            Command::AudioDelay(step) => {
                if self.profile.volume {
                    self.change_delay(true, Some(step));
                }
            }
            Command::ToggleClearerDialogue => {
                if self.profile.volume {
                    self.toggle_clearer_dialogue();
                }
            }
            Command::CycleRepeat => self.cycle_repeat(),
            Command::RepeatAb => {
                if self.profile.ab_loop {
                    self.cycle_ab_loop();
                }
            }
            Command::ToggleFillScreen => self.toggle_fill_screen(),
            Command::ShowPlaylist => self.toggle_playlist(),
            Command::OpenAddress => self.prompt_address(),
            Command::PasteAddress => self.paste_address(),
            Command::ShowStatistics => self.toggle_statistics(),
            Command::ShowImageInfo => self.toggle_image_info(),
            Command::OpenFile => dialogs::pick_file(self.hwnd, WM_FILE_PICKED, PickKind::Media),
            Command::Screenshot => self.screenshot(),
            Command::Quit => self.request_close(),
            Command::LookStep { yaw, pitch } => {
                if self.is_360() {
                    self.look_step(yaw, pitch);
                }
            }
            Command::ZoomView(d) => {
                if self.is_360() {
                    self.zoom_view(f64::from(d));
                }
            }
            Command::ResetView => self.reset_view(),
            Command::ToggleSlideshow => self.toggle_slideshow(),
            Command::ToggleMotion => self.toggle_motion(),
            Command::ImageToggleActualSize => self.toggle_image_actual_size(None),
            Command::ImageZoom(steps) => self.zoom_image_by_key(steps),
            Command::ImageResetView => self.reset_image_view(),
            Command::RotateStep(dir) => self.rotate_image_step(dir),
            // Handled by `model_command` while a model is open; nothing otherwise.
            Command::ModelZoom(_)
            | Command::ModelResetView
            | Command::ToggleTurntable
            | Command::ToggleWireframe => {}
            Command::MoveFocus { backwards } => self.move_focus(backwards),
            Command::ActivateFocused => {
                self.reconcile_focus();
                if let Some(id) = self.focus
                    && self.is_widget_activatable(id)
                {
                    self.activate(id);
                }
            }
        }
    }

    /// A picture shown as a 360 view keeps the keys of a picture, and the commands that would zoom
    /// or fit the flat picture act on the view instead ([`view_instead`]). True when `cmd` was one.
    fn on_view_instead(&mut self, cmd: Command) -> bool {
        if !self.is_360() || self.profile.keys != KeyScope::Image {
            return false;
        }
        match view_instead(cmd) {
            Some(ViewInstead::Zoom(steps)) => self.zoom_view(f64::from(steps)),
            Some(ViewInstead::Reset) => self.reset_view(),
            None => return false,
        }
        true
    }

    fn seek_relative(&mut self, secs: f64) {
        if !self.profile.timeline {
            return;
        }
        self.recent_user_seeked();
        self.engine.run("seek", move |p| p.seek_relative(secs));
        self.osd(Osd::SeekOffset(secs));
    }

    pub(crate) fn set_speed(&mut self, v: f64) {
        self.st.speed = v;
        self.engine.run("speed", move |p| p.set_speed(v));
        self.osd(Osd::Speed(v));
    }

    fn step_chapter(&mut self, delta: i32) {
        let Some(info) = self.info.as_ref() else {
            return;
        };
        if info.chapters.is_empty() {
            return;
        }
        let starts: Vec<f64> = info.chapters.iter().map(|c| c.start).collect();
        let Some(target) =
            lanterna_core::media::chapters::step_target(&starts, self.st.position, delta > 0)
        else {
            return;
        };
        let title = info.chapters[target].title.clone();
        if delta > 0 {
            self.engine.run("next chapter", |p| p.next_chapter());
        } else {
            self.engine
                .run("previous chapter", |p| p.previous_chapter());
        }
        self.osd(Osd::Chapter(target, title));
    }
}
