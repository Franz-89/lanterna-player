//! The commands and the rules that decide whether one runs now.

use crate::media::profile::{KeyScope, MediaProfile, Renderer};
use crate::model3d::{ModelLayer, ModelLayers};

/// Everything the user can ask for with the keyboard (and, for some, the mouse, the menus or the phone).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Command {
    TogglePause,
    ToggleFullscreen,
    /// Esc: closes what is open, leaves the compact window or full screen.
    LeaveFullscreen,
    /// Picture-in-Picture: the compact window that stays on top.
    TogglePip,
    /// Seek by a fixed number of seconds.
    SeekSecs(f64),
    /// Seek by `settings.seek_step_secs` in the direction of the sign.
    SeekStep(i32),
    /// Jump to `percent * 10` percent of the duration (0 to 9).
    SeekPercent(u8),
    /// One frame while a video is paused, otherwise one minute.
    FrameOrMinute(i32),
    /// One frame back or forward, only while paused.
    FrameStep(i32),
    /// Volume in steps of `settings.volume_step`.
    VolumeStep(i32),
    ToggleMute,
    /// Speed in steps of a quarter.
    SpeedStep(i32),
    SpeedReset,
    NextChapter,
    PreviousChapter,
    /// Skips the intro, recap, credits or preview being played, or undoes the automatic skip.
    SkipIntro,
    /// Marks the start of the intro of the series, then its end.
    MarkIntro,
    /// The next setting of the sleep timer.
    CycleSleepTimer,
    NextFile,
    PreviousFile,
    ToggleSubtitles,
    CycleSubtitles,
    CycleAudio,
    /// The subtitle delay by this many milliseconds.
    SubtitleDelay(i64),
    /// The audio delay by this many milliseconds.
    AudioDelay(i64),
    ToggleClearerDialogue,
    /// Off, repeat the file, repeat the folder.
    CycleRepeat,
    /// Sets point A, then point B, then clears the A-B repeat.
    RepeatAb,
    /// The picture fills the window, cropping what does not fit.
    ToggleFillScreen,
    ShowPlaylist,
    OpenFile,
    /// Asks for a network address to open.
    OpenAddress,
    /// Opens the address on the clipboard.
    PasteAddress,
    ShowStatistics,
    Screenshot,
    Quit,
    /// Closes the player window (macOS, where the app keeps running without one).
    CloseWindow,
    /// The context menu from the keyboard.
    ShowMenu,
    OpenSettings,
    ShowShortcuts,
    /// Moves the keyboard focus ring over the controls.
    MoveFocus {
        backwards: bool,
    },
    /// Presses the focused control.
    ActivateFocused,
    /// Turns the 360 view, or a 3D model, by steps of 15 degrees, `yaw` right (+) and `pitch` up (+).
    LookStep {
        yaw: i32,
        pitch: i32,
    },
    /// Narrower (+) or wider (-) field of view of the 360 view.
    ZoomView(i32),
    /// Back to the initial 360 view.
    ResetView,
    /// Starts or stops the slideshow.
    ToggleSlideshow,
    /// Between fitting the window and the actual size of a picture.
    ImageToggleActualSize,
    /// Zooms a picture in (+) or out (-) around the centre.
    ImageZoom(i32),
    /// Fits the picture in the window again.
    ImageResetView,
    /// Turns a picture a quarter clockwise (+1) or counterclockwise (-1).
    RotateStep(i32),
    /// The information panel of the picture or the 3D model.
    ShowImageInfo,
    /// Opens or closes the photo editor.
    EditPicture,
    /// Plays the motion of a photo, or brings the picture back.
    ToggleMotion,
    /// Zooms a 3D model in (+) or out (-) around the centre.
    ModelZoom(i32),
    /// Back to the first view of a 3D model.
    ModelResetView,
    /// A 3D model turns by itself, or stops.
    ToggleTurntable,
    /// A 3D model is drawn as edges, or filled again.
    ToggleWireframe,
    /// A layer of the look of a 3D model (colour, relief, metal, glow, shadows) is switched.
    ToggleModelLayer(ModelLayer),
}

/// What the player is doing, as far as the commands care.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Situation {
    /// A file is open.
    pub has_media: bool,
    /// What the kind of the open file allows.
    pub profile: MediaProfile,
    /// The picture is shown as a sphere.
    pub is_360: bool,
    pub paused: bool,
    /// The file plays on a TV.
    pub casting: bool,
    /// The layers the open 3D model has (`ModelViewState::available`).
    pub model_layers: ModelLayers,
}

impl Command {
    /// Whether holding the key keeps repeating the command: seeking, volume, stepping, the 360 view, zoom
    /// and delays do, every other command runs once per press.
    pub fn repeats(self) -> bool {
        matches!(
            self,
            Command::SeekStep(_)
                | Command::SeekSecs(_)
                | Command::VolumeStep(_)
                | Command::FrameOrMinute(_)
                | Command::FrameStep(_)
                | Command::LookStep { .. }
                | Command::ZoomView(_)
                | Command::ImageZoom(_)
                | Command::ModelZoom(_)
                | Command::SubtitleDelay(_)
                | Command::AudioDelay(_)
        )
    }

    /// Whether the command also works with nothing open.
    pub fn works_without_media(self) -> bool {
        matches!(
            self,
            Command::ToggleFullscreen
                | Command::LeaveFullscreen
                | Command::OpenFile
                | Command::OpenAddress
                | Command::PasteAddress
                | Command::Quit
                | Command::CloseWindow
                | Command::VolumeStep(_)
                | Command::ToggleMute
                | Command::OpenSettings
                | Command::ShowShortcuts
                | Command::ShowMenu
                | Command::ToggleClearerDialogue
                | Command::CycleSleepTimer
                | Command::MoveFocus { .. }
                | Command::ActivateFocused
        )
    }

    /// What `self` does now: the command to run, or `None` when it does nothing. The answer can be another
    /// command: Shift+arrow is a frame or a minute, and the zoom and fit keys of a picture act on its 360 view
    /// while it is shown as one.
    ///
    /// What depends on more than the [`Situation`] (a list with a next file, a photo with a clip, a chapter to
    /// go to) stays with the command itself, which says so on screen.
    pub fn resolve(self, now: &Situation) -> Option<Command> {
        if !now.has_media {
            return self.works_without_media().then_some(self);
        }
        let command = match self {
            Command::FrameOrMinute(steps)
                if now.paused && now.profile.frame_step && !now.casting =>
            {
                Command::FrameStep(steps)
            }
            Command::FrameOrMinute(steps) => Command::SeekSecs(f64::from(steps) * 60.0),
            Command::ImageZoom(steps) if now.picture_as_sphere() => Command::ZoomView(steps),
            Command::ImageToggleActualSize | Command::ImageResetView | Command::RotateStep(_)
                if now.picture_as_sphere() =>
            {
                Command::ResetView
            }
            other => other,
        };
        now.allows(command).then_some(command)
    }
}

impl Situation {
    /// A picture in the 360 view: it keeps the keys of a picture.
    fn picture_as_sphere(&self) -> bool {
        self.is_360 && self.profile.keys == KeyScope::Image
    }

    /// A 3D model is open: core draws it, and mpv holds no file.
    fn model(&self) -> bool {
        self.profile.renderer == Renderer::Model
    }

    /// Whether the open file, and the TV it may play on, have what `command` works on.
    fn allows(&self, command: Command) -> bool {
        let p = &self.profile;
        match command {
            Command::TogglePause => p.play_pause,
            Command::SeekSecs(_)
            | Command::SeekStep(_)
            | Command::SeekPercent(_)
            | Command::FrameOrMinute(_) => p.timeline,
            // Chapters, speed, frame steps and a stretch that loops do not exist on the TV.
            Command::NextChapter | Command::PreviousChapter => p.timeline && !self.casting,
            Command::SpeedStep(_) | Command::SpeedReset => p.speed && !self.casting,
            Command::FrameStep(_) => p.frame_step && self.paused && !self.casting,
            Command::VolumeStep(_)
            | Command::ToggleMute
            | Command::CycleAudio
            | Command::AudioDelay(_)
            | Command::ToggleClearerDialogue => p.volume,
            Command::ToggleSubtitles | Command::CycleSubtitles | Command::SubtitleDelay(_) => {
                p.subtitles
            }
            Command::SkipIntro | Command::MarkIntro => p.series,
            Command::CycleSleepTimer => p.sleep_timer,
            Command::RepeatAb => p.ab_loop && !self.casting,
            Command::ToggleFillScreen => p.fill_screen,
            Command::TogglePip => p.pip,
            Command::Screenshot => p.screenshot,
            Command::ToggleSlideshow => p.slideshow,
            Command::ImageToggleActualSize | Command::ImageZoom(_) | Command::ImageResetView => {
                p.zoom_pan
            }
            Command::RotateStep(_) => p.rotate,
            Command::ShowImageInfo => p.info,
            Command::EditPicture => p.edit && !self.is_360,
            Command::ToggleMotion => p.image_pipeline,
            Command::LookStep { .. } => self.is_360 || self.model(),
            Command::ZoomView(_) | Command::ResetView => self.is_360,
            Command::ModelZoom(_)
            | Command::ModelResetView
            | Command::ToggleTurntable
            | Command::ToggleWireframe => self.model(),
            Command::ToggleModelLayer(layer) => self.model() && self.model_layers.contains(layer),
            // A model has no playback to repeat, and nothing mpv can tell about it.
            Command::CycleRepeat | Command::ShowStatistics => !self.model(),
            Command::ToggleFullscreen
            | Command::LeaveFullscreen
            | Command::NextFile
            | Command::PreviousFile
            | Command::ShowPlaylist
            | Command::OpenFile
            | Command::OpenAddress
            | Command::PasteAddress
            | Command::Quit
            | Command::CloseWindow
            | Command::ShowMenu
            | Command::OpenSettings
            | Command::ShowShortcuts
            | Command::MoveFocus { .. }
            | Command::ActivateFocused => true,
        }
    }
}
