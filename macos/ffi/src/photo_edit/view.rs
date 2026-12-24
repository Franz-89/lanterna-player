//! What Swift paints and describes: plain copies of the parts of the panel and of the crop frame.

use lanterna_core as lc;
use lc::panels::photo_edit::{
    self as core, Channel, EditHold, EditIcon, PartId, PartKind, PartView, PictureCursor,
};

use super::Editing;
use crate::bar::LayoutRect;
use crate::mirror::mirror_enum;

/// The picture on a button or a tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum EditorIcon {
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

mirror_enum!(
    EditIcon, EditorIcon;
    Crop, Light, Color, Curves, Effects, TurnLeft, TurnRight, Mirror, Undo, Redo, Reset, Compare,
);

/// A curve of the graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum EditorChannel {
    All,
    Red,
    Green,
    Blue,
}

mirror_enum!(Channel, EditorChannel; All, Red, Green, Blue);

/// The shape of the pointer over the picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum EditorCursor {
    Move,
    ResizeX,
    ResizeY,
    /// From the top left to the bottom right.
    ResizeFalling,
    /// From the bottom left to the top right.
    ResizeRising,
    Pick,
}

mirror_enum!(
    PictureCursor, EditorCursor;
    Move, ResizeX, ResizeY, ResizeFalling, ResizeRising, Pick,
);

/// 0 to 1 across and up the graph.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct EditorPoint {
    pub x: f64,
    pub y: f64,
}

fn points(list: &[(f32, f32)]) -> Vec<EditorPoint> {
    list.iter()
        .map(|(x, y)| EditorPoint {
            x: (*x).into(),
            y: (*y).into(),
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct EditorCurve {
    pub channel: EditorChannel,
    pub line: Vec<EditorPoint>,
}

/// The graph of the curves.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct EditorGraph {
    /// Where the graph is drawn, inside the part.
    pub plot: LayoutRect,
    /// The curves that change something, then the one that is edited.
    pub curves: Vec<EditorCurve>,
    /// The heights of the bars of the histogram, 0 to 1, side by side.
    pub histogram: Vec<f64>,
    /// The points of the edited curve.
    pub points: Vec<EditorPoint>,
    pub selected: Option<u32>,
}

/// The numbers of a slider, in the unit it shows.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct EditorRange {
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub step: f64,
}

#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum EditorPartKind {
    Title,
    Label,
    /// A wrapped text in the small font.
    Note,
    Tab {
        selected: bool,
        icon: EditorIcon,
    },
    Button {
        primary: bool,
        /// Drawn in place of the name, which is the tooltip then.
        icon: Option<EditorIcon>,
    },
    /// The round button in the corner.
    Close,
    Toggle {
        on: bool,
        icon: Option<EditorIcon>,
    },
    /// A choice of a group.
    Segment {
        selected: bool,
    },
    Slider {
        /// Where the knob is, 0 to 1 along `track`.
        fraction: f64,
        /// Where the filled part starts.
        origin: f64,
        track: LayoutRect,
        range: EditorRange,
    },
    Graph {
        graph: EditorGraph,
    },
}

impl From<PartKind> for EditorPartKind {
    fn from(kind: PartKind) -> Self {
        match kind {
            PartKind::Title => Self::Title,
            PartKind::Label => Self::Label,
            PartKind::Note => Self::Note,
            PartKind::Tab { selected, icon } => Self::Tab {
                selected,
                icon: icon.into(),
            },
            PartKind::Button { primary, icon } => Self::Button {
                primary,
                icon: icon.map(Into::into),
            },
            PartKind::Close => Self::Close,
            PartKind::Toggle { on, icon } => Self::Toggle {
                on,
                icon: icon.map(Into::into),
            },
            PartKind::Segment { selected } => Self::Segment { selected },
            PartKind::Slider {
                fraction,
                origin,
                track,
                range,
            } => Self::Slider {
                fraction: fraction.into(),
                origin: origin.into(),
                track: track.into(),
                range: EditorRange {
                    value: range.value,
                    min: range.min,
                    max: range.max,
                    step: range.step,
                },
            },
            PartKind::Graph(graph) => Self::Graph {
                graph: graph.into(),
            },
        }
    }
}

impl From<core::Graph> for EditorGraph {
    fn from(graph: core::Graph) -> Self {
        Self {
            plot: graph.plot.into(),
            curves: graph
                .curves
                .iter()
                .map(|curve| EditorCurve {
                    channel: curve.channel.into(),
                    line: points(&curve.line),
                })
                .collect(),
            histogram: graph.histogram.iter().map(|h| f64::from(*h)).collect(),
            points: points(&graph.points),
            selected: graph.selected.map(|i| i as u32),
        }
    }
}

/// The colour of a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum EditorTone {
    Plain,
    /// The title of what follows.
    Warm,
    Dim,
    /// What went wrong.
    Warning,
}

/// A part as it is now, in points from the top left corner of the panel.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct EditorPart {
    /// A number that is always the same part.
    pub id: i32,
    /// Scrolled, also where it is cut or out of sight.
    pub rect: LayoutRect,
    /// What of it shows; `None` when it is scrolled out of sight.
    pub visible: Option<LayoutRect>,
    /// It moves with the scrolling and is cut by the area that scrolls.
    pub scrolls: bool,
    pub kind: EditorPartKind,
    /// The text of the part, and its name for VoiceOver.
    pub name: String,
    /// What it is set to, in words; empty when that says nothing.
    pub value: String,
    /// The colour of a title, a label or a note.
    pub tone: EditorTone,
    pub enabled: bool,
    /// The keyboard is on it.
    pub focused: bool,
    pub hovered: bool,
    pub pressed: bool,
    /// Read aloud when it comes or changes: the user is not on it.
    pub spoken: bool,
    /// Its name may not show whole: then it gets a tip.
    pub may_need_tip: bool,
}

fn tone(part: &PartView) -> EditorTone {
    match (&part.kind, part.id) {
        (PartKind::Note, PartId::Message) => EditorTone::Warning,
        (PartKind::Note, _) => EditorTone::Dim,
        (PartKind::Label, PartId::Saving) => EditorTone::Plain,
        (PartKind::Label, _) => EditorTone::Warm,
        _ => EditorTone::Plain,
    }
}

fn part(part: PartView, viewport: lc::controls::Rect) -> EditorPart {
    EditorPart {
        id: part.id.code(),
        rect: part.rect.into(),
        visible: part.visible().map(Into::into),
        scrolls: part.clip == viewport,
        tone: tone(&part),
        spoken: part.id.is_spoken(),
        may_need_tip: part.may_need_tip(),
        kind: part.kind.into(),
        name: part.name,
        value: part.value,
        enabled: part.enabled,
        focused: part.focused,
        hovered: part.hovered,
        pressed: part.pressed,
    }
}

/// A line in points of the surface.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct EditorLine {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
}

impl From<core::Line> for EditorLine {
    fn from(((x1, y1), (x2, y2)): core::Line) -> Self {
        Self {
            x1: x1.into(),
            y1: y1.into(),
            x2: x2.into(),
            y2: y2.into(),
        }
    }
}

/// Lines of one width.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct EditorStrokes {
    pub width: f64,
    pub lines: Vec<EditorLine>,
}

/// What is painted of the crop frame, in points from the top left corner of the surface, in this order.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct EditorCropShape {
    /// What is cut away: it goes dark.
    pub outside: Vec<LayoutRect>,
    /// The lines at the thirds, for while the frame is dragged or has the keyboard.
    pub thirds: Vec<EditorLine>,
    /// The frame, with the line of its edge around it.
    pub frame: LayoutRect,
    /// The handles: first the lines of the edge, then the ones on top.
    pub arms: Vec<EditorStrokes>,
}

impl From<core::CropShape> for EditorCropShape {
    fn from(shape: core::CropShape) -> Self {
        Self {
            outside: shape.outside.map(Into::into).into(),
            thirds: shape.thirds.map(Into::into).into(),
            frame: shape.frame.into(),
            arms: shape
                .arms
                .map(|(width, lines)| EditorStrokes {
                    width: width.into(),
                    lines: lines.into_iter().map(Into::into).collect(),
                })
                .into(),
        }
    }
}

/// The crop frame over the picture.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct EditorCropFrame {
    /// Its number for `PhotoEditor::focus_part`.
    pub id: i32,
    /// In pixels from the top left corner of the surface.
    pub rect: LayoutRect,
    pub name: String,
    pub value: String,
    /// The keyboard is on it.
    pub focused: bool,
    /// It is being dragged.
    pub dragged: bool,
}

/// The panel, and what the editor shows over the picture.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct EditorView {
    /// In the order of the Tab key.
    pub parts: Vec<EditorPart>,
    /// The area that scrolls.
    pub viewport: LayoutRect,
    /// The top of the fixed footer, for the line above it.
    pub footer_top: Option<f64>,
    pub scroll: f64,
    pub max_scroll: f64,
    /// The keyboard was used last: the ring shows on the part that has it.
    pub focus_visible: bool,
    /// The number of the part the keyboard is on.
    pub focus: i32,
    pub crop: Option<EditorCropFrame>,
    /// Something of the editor is on the picture, so its place matters.
    pub needs_picture: bool,
    /// A run of key presses is open: it ends `edit_key_run()` seconds after the last one.
    pub settles: bool,
    /// The editor may still close: the question about unsaved changes is open, or a save runs.
    pub leaving: bool,
    /// The editor is over.
    pub closed: bool,
}

pub(super) fn of(editing: &Editing) -> EditorView {
    let panel = &editing.panel;
    let viewport = panel.viewport();
    let crop = panel.crop_frame().map(|frame| {
        let (name, value) = panel.crop_frame_text();
        let [x, y, width, height] = frame.rect();
        EditorCropFrame {
            id: PartId::CropFrame.code(),
            rect: LayoutRect {
                x,
                y,
                width,
                height,
            },
            name,
            value,
            focused: panel.focus() == PartId::CropFrame,
            dragged: editing.flow.hold() == Some(EditHold::Picture),
        }
    });
    EditorView {
        parts: panel
            .parts()
            .into_iter()
            .map(|p| part(p, viewport))
            .collect(),
        viewport: viewport.into(),
        footer_top: panel.footer_top().map(Into::into),
        scroll: panel.scroll().into(),
        max_scroll: panel.max_scroll().into(),
        focus_visible: panel.focus_visible,
        focus: panel.focus().code(),
        crop,
        needs_picture: !editing.flow.closed() && panel.needs_picture(),
        settles: panel.settles(),
        leaving: editing.flow.leaving(panel),
        closed: editing.flow.closed(),
    }
}
