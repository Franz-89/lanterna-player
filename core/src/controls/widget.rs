//! The controls over the video by name, and the sets of them a bar shows.

use crate::media::profile::BarSet;
use crate::theme::*;

/// A control the pointer, the keyboard or a screen reader can be on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WidgetId {
    Previous,
    PlayPause,
    Next,
    Mute,
    Volume,
    Elapsed,
    Seek,
    Total,
    /// The compact window: opens or closes the text of the speech.
    Transcript,
    Subtitles,
    /// Pictures: switches between the whole picture and its actual size.
    Zoom,
    /// Pictures: a quarter turn clockwise.
    Rotate,
    /// Pictures: opens or closes the photo editor.
    Edit,
    /// Pictures: plays the clip of a motion photo, or brings the picture back.
    Motion,
    /// Pictures: starts or stops the slideshow.
    Slideshow,
    /// Pictures and 3D models: opens or closes the information panel.
    Info,
    /// 3D models: back to the first view.
    ResetView,
    /// 3D models: the model turns by itself.
    Turntable,
    /// 3D models: the edges instead of the faces.
    Wireframe,
    /// The gear.
    Settings,
    Pip,
    /// The list of TVs: shown while one is known.
    Cast,
    Fullscreen,
    /// Picture-in-Picture: back to the normal window.
    Restore,
    /// Picture-in-Picture: closes the window.
    Close,
    /// Above the bar: skips an intro, a recap or the credits, or undoes the automatic skip.
    Skip,
    /// Above the bar: plays the next episode.
    NextPlay,
    /// The empty window: opens a file.
    OpenFile,
    /// The empty window: opens the panel that converts files.
    Convert,
    /// The empty window: a recent file, by its row.
    Recent(u8),
}

impl WidgetId {
    /// The controls of the bar, in the order that decides which one takes the focus of a control that goes away.
    pub const BAR: [WidgetId; 25] = [
        WidgetId::Previous,
        WidgetId::PlayPause,
        WidgetId::Next,
        WidgetId::Mute,
        WidgetId::Volume,
        WidgetId::Elapsed,
        WidgetId::Seek,
        WidgetId::Total,
        WidgetId::Transcript,
        WidgetId::Subtitles,
        WidgetId::Zoom,
        WidgetId::Rotate,
        WidgetId::Edit,
        WidgetId::Motion,
        WidgetId::Slideshow,
        WidgetId::ResetView,
        WidgetId::Turntable,
        WidgetId::Wireframe,
        WidgetId::Info,
        WidgetId::Settings,
        WidgetId::Pip,
        WidgetId::Cast,
        WidgetId::Fullscreen,
        WidgetId::Restore,
        WidgetId::Close,
    ];

    pub const fn is_empty_state(self) -> bool {
        matches!(self, Self::OpenFile | Self::Convert | Self::Recent(_))
    }

    /// The buttons above the bar.
    pub const fn is_prompt(self) -> bool {
        matches!(self, Self::Skip | Self::NextPlay)
    }

    /// The two times.
    pub const fn is_time(self) -> bool {
        matches!(self, Self::Elapsed | Self::Total)
    }

    pub const fn is_slider(self) -> bool {
        matches!(self, Self::Seek | Self::Volume)
    }

    /// A button that switches something on and off: a screen reader says which.
    pub const fn is_toggle(self) -> bool {
        matches!(
            self,
            Self::Subtitles
                | Self::Transcript
                | Self::Motion
                | Self::Slideshow
                | Self::Info
                | Self::Edit
                | Self::Turntable
                | Self::Wireframe
        )
    }

    /// The speaker and its slider, which open the slider.
    pub const fn is_volume(self) -> bool {
        matches!(self, Self::Mute | Self::Volume)
    }
}

/// Which bar the window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum BarMode {
    /// The full transport bar.
    #[default]
    Timeline,
    /// The bar of the Picture-in-Picture window: restore, play / pause and close. A state of the window, not
    /// something a file asks for.
    Pip,
    /// The bar beside the cover in the compact window: one row of smaller buttons.
    Compact,
    /// The bar of a picture.
    Picture,
    /// The bar of a 3D model: the files, the view and full screen.
    Model,
}

impl BarMode {
    /// The bar for a file that asks for `set`. `framed` is true while the compact window has its compact size:
    /// elsewhere (full screen) the full bar stands in for the compact one.
    pub const fn of(set: BarSet, framed: bool) -> Self {
        match set.shown(framed) {
            BarSet::Timeline => Self::Timeline,
            BarSet::Compact => Self::Compact,
            BarSet::Picture => Self::Picture,
            BarSet::Model => Self::Model,
        }
    }

    pub const fn height(self) -> f32 {
        match self {
            Self::Timeline | Self::Picture | Self::Model => BAR_H,
            Self::Pip => PIP_BAR_H,
            Self::Compact => AUDIO_BAR_H,
        }
    }

    /// From the bar to the edges of the window.
    pub const fn margin(self) -> f32 {
        match self {
            Self::Timeline | Self::Picture | Self::Model => BAR_MARGIN,
            Self::Pip => PIP_BAR_MARGIN,
            Self::Compact => AUDIO_PAD,
        }
    }

    /// The bar has the speaker with the slider that opens beside it.
    pub const fn has_volume(self) -> bool {
        matches!(self, Self::Timeline | Self::Compact)
    }

    /// The sizes of the icons: play / pause, and every other button.
    pub const fn icon_sizes(self) -> (f32, f32) {
        match self {
            Self::Compact => (AUDIO_PLAY_ICON_SIZE, AUDIO_ICON_SIZE),
            _ => (BAR_ICON_SIZE, PANEL_ICON_SIZE),
        }
    }
}
