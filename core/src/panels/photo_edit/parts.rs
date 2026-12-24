//! What the panel is made of: the parts, by name, and what an app needs to paint and to describe one.

use std::sync::Arc;

use crate::controls::Rect;

/// A part of the panel. An assistive client keeps the number of a part, so a number is never used again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PartId {
    Title = 1,
    Close = 2,

    TabCrop = 10,
    TabLight = 11,
    TabColor = 12,
    TabCurves = 13,
    TabEffects = 14,

    /// The crop frame over the picture: a stop of the keyboard, not a part of the panel
    /// ([`EditPanel::crop_frame`](super::EditPanel::crop_frame)).
    CropFrame = 19,
    ShapeLabel = 20,
    ShapeFree = 21,
    ShapeOriginal = 22,
    ShapeSquare = 23,
    ShapeFourThree = 24,
    ShapeThreeTwo = 25,
    ShapeSixteenNine = 26,
    Landscape = 27,
    Portrait = 28,
    Straighten = 30,
    TurnLeft = 31,
    TurnRight = 32,
    Mirror = 33,

    Enhance = 40,
    Exposure = 41,
    Contrast = 42,
    Highlights = 43,
    Shadows = 44,

    AutoWhite = 50,
    PickGray = 51,
    PickGrayHint = 52,
    Temperature = 53,
    Tint = 54,
    Saturation = 55,

    ChannelAll = 60,
    ChannelRed = 61,
    ChannelGreen = 62,
    ChannelBlue = 63,
    Graph = 64,
    RemovePoint = 65,
    ResetCurve = 66,
    LevelsLabel = 67,
    Black = 68,
    Midtones = 69,
    White = 70,

    EffectNone = 80,
    EffectBlackWhite = 81,
    EffectSepia = 82,
    EffectWarm = 83,
    EffectCool = 84,
    EffectVintage = 85,
    EffectAmount = 86,
    Vignette = 87,

    Undo = 100,
    Redo = 101,
    Reset = 102,
    Compare = 103,
    SaveCopy = 104,
    Overwrite = 105,
    Saving = 106,
    CancelSave = 107,
    /// Why the file is not overwritten.
    Refusal = 108,
    /// What went wrong last.
    Message = 109,

    PageText = 120,
    Losses = 121,
    PageOverwrite = 122,
    PageSaveCopy = 123,
    PageDiscard = 124,
    /// Goes back to the editor: Cancel, or Keep editing.
    PageBack = 125,
}

impl PartId {
    /// The number of the part, for UI Automation and its like.
    pub const fn code(self) -> i32 {
        self as i32
    }

    /// A text that a screen reader reads aloud when it comes or changes: the user is not on it.
    pub const fn is_spoken(self) -> bool {
        matches!(
            self,
            Self::PageText | Self::Losses | Self::Message | Self::Saving | Self::PickGrayHint
        )
    }
}

/// The pages of adjustments.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tab {
    Crop,
    Light,
    Color,
    Curves,
    Effects,
}

/// The curve that is edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Channel {
    All,
    Red,
    Green,
    Blue,
}

impl Channel {
    pub const ALL: [Channel; 4] = [Channel::All, Channel::Red, Channel::Green, Channel::Blue];
}

/// The picture on a button or a tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EditIcon {
    Crop,
    Light,
    Color,
    Curves,
    Effects,
    TurnLeft,
    TurnRight,
    Mirror,
    Undo,
    Redo,
    Reset,
    Compare,
}

impl EditIcon {
    /// Its name among the Material Symbols (`shared/icons/material`).
    pub const fn symbol(self) -> &'static str {
        match self {
            Self::Crop => "crop",
            Self::Light => "exposure",
            Self::Color => "palette",
            Self::Curves => "show_chart",
            Self::Effects => "filter_vintage",
            Self::TurnLeft => "rotate_left",
            Self::TurnRight => "rotate_right",
            Self::Mirror => "flip",
            Self::Undo => "undo",
            Self::Redo => "redo",
            Self::Reset => "restart_alt",
            Self::Compare => "compare",
        }
    }
}

/// The numbers of a slider, in the unit it shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SliderRange {
    pub value: f64,
    pub min: f64,
    pub max: f64,
    /// What an arrow key moves.
    pub step: f64,
    /// What Page Up and Page Down move.
    pub page: f64,
}

/// A curve ready to be drawn: from left to right, 0 to 1 along both axes, up is 1.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawnCurve {
    pub channel: Channel,
    pub line: Vec<(f32, f32)>,
}

/// The graph of the curves. Everything in it is 0 to 1 across and up `plot`.
#[derive(Debug, Clone, PartialEq)]
pub struct Graph {
    /// Where the graph is drawn, inside the part: around it there is room for the points at its edges.
    pub plot: Rect,
    /// The curves that change something, then the one that is edited.
    pub curves: Vec<DrawnCurve>,
    /// The heights of the bars of the histogram, side by side; empty until there is one.
    pub histogram: Arc<[f32]>,
    /// The points of the edited curve.
    pub points: Vec<(f32, f32)>,
    pub selected: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PartKind {
    /// The title of the panel.
    Title,
    /// The title of what follows.
    Label,
    /// A wrapped text in the small font.
    Note,
    Tab {
        selected: bool,
        icon: EditIcon,
    },
    Button {
        /// The one the panel suggests.
        primary: bool,
        /// Drawn in place of the name when there is one; the name is its tooltip then.
        icon: Option<EditIcon>,
    },
    /// The round button in the corner.
    Close,
    Toggle {
        on: bool,
        icon: Option<EditIcon>,
    },
    /// A choice of a group, of which one is always selected.
    Segment {
        selected: bool,
    },
    Slider {
        /// Where the knob is, 0 to 1 along `track`.
        fraction: f32,
        /// Where the filled part starts.
        origin: f32,
        /// The line the knob moves on; the name and the value go above it.
        track: Rect,
        range: SliderRange,
    },
    Graph(Graph),
}

/// A part as it is now.
#[derive(Debug, Clone, PartialEq)]
pub struct PartView {
    pub id: PartId,
    /// In panel coordinates, scrolled, also where it is cut or out of sight.
    pub rect: Rect,
    /// What cuts it: the area that scrolls, or the whole panel for a fixed part.
    pub clip: Rect,
    pub kind: PartKind,
    /// The text of the part, and its name for a screen reader.
    pub name: String,
    /// What it is set to, in words; empty when that says nothing.
    pub value: String,
    pub enabled: bool,
    /// The keyboard is on it. The ring is drawn only while
    /// [`EditPanel::focus_visible`](super::EditPanel::focus_visible) is set.
    pub focused: bool,
    pub hovered: bool,
    pub pressed: bool,
}

impl PartView {
    /// What of the part shows; `None` when it is scrolled out of sight.
    pub fn visible(&self) -> Option<Rect> {
        super::layout::overlap(self.rect, self.clip)
    }
}
