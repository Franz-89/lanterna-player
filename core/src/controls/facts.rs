//! Which controls of the bar can be used, which are on, and what they are called.

use super::BarMode;
use super::WidgetId::{self, *};
use super::layout::LayoutParams;
use crate::ModelViewState;
use crate::common::text::{TemplateMode, format_template};
use crate::input::{Command, Platform, Texts, tooltip_key};
use crate::media::profile::{KeyScope, MediaProfile, Renderer};
use crate::menu::{Availability, MenuFacts};

/// The state of the player the controls of the bar depend on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BarFacts {
    pub has_media: bool,
    /// Another file was asked for and is not open yet.
    pub loading: bool,
    /// What the kind of the open file allows.
    pub profile: MediaProfile,
    /// The picture is shown as a sphere.
    pub is_360: bool,
    /// The length of the file is known.
    pub has_duration: bool,
    pub paused: bool,
    /// Playback of the local file reached its end.
    pub ended: bool,
    pub muted: bool,
    /// There is a file to step to.
    pub has_previous: bool,
    pub has_next: bool,
    /// The file has subtitle tracks.
    pub has_subtitles: bool,
    pub subtitles_on: bool,
    /// Subtitles can be generated from the sound of the file.
    pub can_generate_subtitles: bool,
    /// The picture is zoomed past the whole picture.
    pub image_zoomed: bool,
    /// The playlist has files for a slideshow.
    pub can_slideshow: bool,
    pub slideshow: bool,
    /// The picture has a clip to play.
    pub can_motion: bool,
    pub motion: bool,
    pub image_info_open: bool,
    /// The photo editor is open.
    pub edit_open: bool,
    /// The switches of the open 3D model.
    pub model: Option<ModelViewState>,
    pub gear_open: bool,
    /// A TV is known.
    pub cast_available: bool,
    pub casting: bool,
    /// The transcript panel is open.
    pub transcript_open: bool,
    pub fullscreen: bool,
    /// The total time counts down.
    pub show_remaining: bool,
}

impl BarFacts {
    /// What the menus allow in the same state.
    fn availability(&self) -> Availability {
        MenuFacts {
            has_media: self.has_media,
            loading: self.loading,
            profile: self.profile,
            is_360: self.is_360,
            casting: self.casting,
            has_previous: self.has_previous,
            has_next: self.has_next,
            slideshow: self.slideshow,
            playlist_count: if self.can_slideshow { 2 } else { 1 },
            can_motion: self.can_motion,
            model: self.model,
            muted: self.muted,
            ..MenuFacts::default()
        }
        // Only casting depends on the system, and its button shows whenever a TV is known.
        .availability(Platform::Windows)
    }

    /// Whether `id` is drawn as a control that works. The speaker and its slider always are: the app says why
    /// when a receiver has the volume.
    pub fn enabled(&self, id: WidgetId) -> bool {
        let can = self.availability();
        match id {
            Previous => can.previous_file,
            Next => can.next_file,
            PlayPause => can.play_pause,
            Elapsed | Total => self.has_media,
            // A model's gear lists its layers: nothing to open when the file has none.
            Settings if self.profile.renderer == Renderer::Model => can.model_layers,
            Settings => self.has_media,
            Seek => can.seek && self.has_duration,
            // Without tracks the button offers to generate them.
            Subtitles => can.subtitles && (self.has_subtitles || self.can_generate_subtitles),
            Transcript => can.transcript,
            Zoom => can.zoom,
            Rotate => can.rotate,
            Edit => can.edit,
            Motion => can.motion,
            Slideshow => can.slideshow,
            Info => can.image_info,
            ResetView | Turntable => can.model,
            Wireframe => can.model_wireframe,
            Pip => can.pip,
            Mute | Volume | Cast | Fullscreen | Restore | Close | Skip | NextPlay | OpenFile
            | Convert | Recent(_) => true,
        }
    }

    /// Whether a click or the keyboard does something on `id`: the times switch between elapsed and remaining
    /// only when the file has a length.
    pub fn usable(&self, id: WidgetId) -> bool {
        self.enabled(id) && (!id.is_time() || self.has_duration)
    }

    /// Whether `id` is drawn as on.
    pub fn active(&self, id: WidgetId) -> bool {
        match id {
            Subtitles => self.has_subtitles && self.subtitles_on,
            Zoom => self.image_zoomed,
            Motion => self.motion,
            Slideshow => self.slideshow,
            Info => self.image_info_open,
            Edit => self.edit_open,
            Turntable => self.model.is_some_and(|model| model.auto_rotate),
            Wireframe => self.model.is_some_and(|model| model.wireframe),
            Settings => self.gear_open,
            Transcript => self.transcript_open,
            Cast => self.casting,
            _ => false,
        }
    }

    /// The row these facts ask for, in `width`. `times` are the widths of the elapsed and the total time.
    pub fn layout_params(
        &self,
        mode: BarMode,
        width: f32,
        volume_open: f32,
        times: (f32, f32),
    ) -> LayoutParams {
        LayoutParams {
            width,
            mode,
            pip_allowed: self.profile.pip,
            cast: self.cast_available,
            transcript: self.profile.transcript,
            motion: self.can_motion,
            play_pause: self.profile.play_pause,
            timeline: self.profile.timeline,
            volume_open,
            elapsed_w: times.0,
            total_w: times.1,
        }
    }

    /// The name of what a click on `id` does and the command with the same effect, for its key. `None` for the
    /// sliders and for the buttons that carry a text of their own.
    fn action(&self, id: WidgetId) -> Option<(&'static str, Option<Command>)> {
        let either = |on: bool, then: &'static str, or: &'static str| if on { then } else { or };
        Some(match id {
            Previous => ("acc_previous", Some(Command::PreviousFile)),
            PlayPause => (
                if self.has_media && self.ended {
                    "acc_replay"
                } else {
                    either(self.paused || !self.has_media, "acc_play", "acc_pause")
                },
                Some(Command::TogglePause),
            ),
            Next => ("acc_next", Some(Command::NextFile)),
            Mute => (
                either(self.muted, "acc_unmute", "acc_mute"),
                Some(Command::ToggleMute),
            ),
            Subtitles if !self.has_subtitles && !self.can_generate_subtitles => {
                ("subtitles_unavailable", None)
            }
            Subtitles => ("acc_subtitles", Some(Command::ToggleSubtitles)),
            Transcript => ("transcript", None),
            Zoom => (
                either(self.image_zoomed, "zoom_fit", "zoom_actual"),
                Some(Command::ImageToggleActualSize),
            ),
            Rotate => ("rotate_clockwise", Some(Command::RotateStep(1))),
            Edit => ("edit_picture", Some(Command::EditPicture)),
            Motion => (
                either(self.motion, "motion_stop", "motion_play"),
                Some(Command::ToggleMotion),
            ),
            Slideshow => (
                either(self.slideshow, "slideshow_stop", "slideshow_start"),
                Some(Command::ToggleSlideshow),
            ),
            Info => ("image_info", Some(Command::ShowImageInfo)),
            ResetView => ("reset_view", Some(Command::ModelResetView)),
            Turntable => ("model_auto_rotate", Some(Command::ToggleTurntable)),
            Wireframe => ("model_wireframe", Some(Command::ToggleWireframe)),
            Settings => ("settings_title", None),
            Pip => ("picture_in_picture", Some(Command::TogglePip)),
            Cast => ("acc_cast", None),
            Fullscreen => (
                either(self.fullscreen, "acc_windowed", "acc_fullscreen"),
                Some(Command::ToggleFullscreen),
            ),
            Elapsed | Total => (
                either(
                    self.show_remaining,
                    "show_elapsed_time",
                    "show_remaining_time",
                ),
                None,
            ),
            Restore => ("pip_restore", None),
            Close => ("pip_close", None),
            Volume | Seek | Skip | NextPlay | OpenFile | Convert | Recent(_) => return None,
        })
    }

    /// What a screen reader calls `id`: the name of its text in the translation files. A time is followed by
    /// what it shows. `None` for the buttons that carry a text of their own.
    pub fn name(&self, id: WidgetId, platform: Platform) -> Option<&'static str> {
        match id {
            Seek => Some("acc_seek"),
            Volume => Some("acc_volume"),
            Elapsed => Some("acc_elapsed"),
            Total if self.show_remaining && self.has_duration => Some("acc_remaining"),
            Total => Some("acc_total"),
            // A switch there, which says on or off after its name; the Mac has a plain button.
            Slideshow if platform != Platform::MacOs => Some("slideshow"),
            _ => self.action(id).map(|(name, _)| name),
        }
    }

    /// The tooltip of `id`: what a click does, with the key that does the same in `scope`. `None` for the
    /// controls whose tooltip is something else.
    pub fn tooltip(
        &self,
        id: WidgetId,
        platform: Platform,
        scope: KeyScope,
        text: Texts,
    ) -> Option<String> {
        let (name, command) = self.action(id)?;
        let label = text(name);
        let key = command.and_then(|command| tooltip_key(platform, command, scope, text));
        Some(match key {
            Some(key) => format_template(
                text("bar_tooltip_with_key"),
                &[("label", label), ("key", &key)],
                TemplateMode::SinglePass,
            ),
            None => label.to_owned(),
        })
    }
}

/// The names of the texts used here, for an app that hands its texts over.
pub fn text_ids() -> &'static [&'static str] {
    &[
        "acc_cast",
        "acc_elapsed",
        "acc_fullscreen",
        "acc_mute",
        "acc_next",
        "acc_pause",
        "acc_play",
        "acc_previous",
        "acc_remaining",
        "acc_replay",
        "acc_seek",
        "acc_subtitles",
        "acc_total",
        "acc_unmute",
        "acc_volume",
        "acc_windowed",
        "bar_tooltip_with_key",
        "edit_picture",
        "image_info",
        "model_auto_rotate",
        "model_wireframe",
        "motion_play",
        "motion_stop",
        "picture_in_picture",
        "pip_close",
        "pip_restore",
        "remaining_time",
        "reset_view",
        "rotate_clockwise",
        "settings_title",
        "show_elapsed_time",
        "show_remaining_time",
        "slideshow",
        "slideshow_start",
        "slideshow_stop",
        "subtitles_unavailable",
        "transcript",
        "zoom_actual",
        "zoom_fit",
    ]
}

#[cfg(test)]
mod tests;
