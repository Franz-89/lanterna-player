//! What Swift paints and describes of a panel of rows: plain copies of its parts, in points from the top left corner
//! of the panel.

use lanterna_core as lc;
use lc::controls::Rect;
use lc::panels::settings::{Control, Part, Row, RowId, SettingsPanel, Stop};
use lc::panels::viewport_height;
use lc::theme::{
    SETTINGS_CONTROL_H, SETTINGS_HEADER_H, SETTINGS_PAD, SETTINGS_W, SWITCH_H, SWITCH_W,
};

use crate::bar::LayoutRect;
use crate::strings::{Key, by_id, text};

/// What a part is for assistive technology.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PanelRole {
    Text,
    Button,
    /// One choice of several: its state is [`PanelItemKind::Segment`]'s `selected`.
    Radio,
    /// A switch: its state is [`PanelItemKind::Toggle`]'s `on`.
    CheckBox,
}

/// How a text is set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PanelTextStyle {
    /// The name of the panel, at the top.
    Title,
    /// The name of a row.
    Label,
    /// The title of a group of rows.
    Heading,
    /// What a row says, or a value that only informs: small, dim, wrapped.
    Note,
}

#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum PanelItemKind {
    Text {
        text: String,
        style: PanelTextStyle,
    },
    /// The value of a stepper (`centered`) or of an action row, in the font of the buttons.
    Value {
        text: String,
        centered: bool,
    },
    Close,
    /// The box behind the control of a stepper, a segmented row or an action row. The keyboard ring is on it.
    Field,
    /// An arrow of a stepper.
    Arrow {
        next: bool,
    },
    Segment {
        text: String,
        selected: bool,
    },
    /// A switch: the item is where a click counts, `pill` where the switch is painted.
    Toggle {
        on: bool,
        pill: LayoutRect,
    },
    /// The button of an action row.
    Action {
        text: String,
    },
    /// A QR code, `size` modules across, row by row, true for a dark one.
    Qr {
        size: u32,
        modules: Vec<bool>,
    },
}

/// A part as it is now.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PanelItem {
    /// A number that is always the same part, also when the rows around it change.
    pub id: i32,
    /// Scrolled, also where it is cut or out of sight.
    pub rect: LayoutRect,
    /// What of it shows; `None` when it is scrolled out of sight.
    pub visible: Option<LayoutRect>,
    /// It moves with the scrolling and is cut by the area that scrolls.
    pub scrolls: bool,
    pub kind: PanelItemKind,
    /// Its name for VoiceOver.
    pub name: String,
    /// What it is set to, in words; empty when that says nothing (or [`PanelRole`] says it).
    pub value: String,
    /// What VoiceOver makes of it; `None` for what is only painted.
    pub role: Option<PanelRole>,
    pub enabled: bool,
    /// The keyboard is on its row.
    pub focused: bool,
    pub hovered: bool,
    pub pressed: bool,
}

/// The panel as it is now. The items come in the order VoiceOver reads them.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PanelScene {
    pub items: Vec<PanelItem>,
    /// The area that scrolls.
    pub viewport: LayoutRect,
    pub scroll: f64,
    pub max_scroll: f64,
    /// The keyboard was used last: the ring shows on the item that has it.
    pub focus_visible: bool,
    pub title: String,
}

const TITLE: i32 = 1;
const CLOSE: i32 = 2;
const FOOTNOTE: i32 = 3;
/// The numbers of a row are its first number and these, so that a row keeps them when others come and go.
const PER_ROW: i32 = 64;
const LABEL: i32 = 1;
const HINT: i32 = 2;
const VALUE: i32 = 3;
const FIELD: i32 = 4;
const TOGGLE: i32 = 5;
const ACTION: i32 = 6;
const PREVIOUS: i32 = 7;
const STEPPER_VALUE: i32 = 8;
const NEXT: i32 = 9;
const HEADING: i32 = 10;
const INFO: i32 = 11;
const SEGMENT: i32 = 16;

fn first_number(row: &Row) -> i32 {
    (row.id as i32 + 1) * PER_ROW
}

/// The number of a part that takes a click.
pub(super) fn part_number(part: Part, rows: &[Row]) -> i32 {
    let row = |i: usize| rows.get(i).map_or(0, first_number);
    match part {
        Part::Close => CLOSE,
        Part::Segment(i, j) => row(i) + SEGMENT + j as i32,
        Part::Previous(i) => row(i) + PREVIOUS,
        Part::Next(i)
            if matches!(
                rows.get(i).map(|r| &r.control),
                Some(Control::Stepper { .. })
            ) =>
        {
            row(i) + NEXT
        }
        Part::Next(i) => row(i) + ACTION,
        Part::Toggle(i) => row(i) + TOGGLE,
    }
}

/// The rows of the remote panel are named by what their buttons do.
fn is_remote(id: RowId) -> bool {
    matches!(
        id,
        RowId::RemoteQr | RowId::RemoteAddress | RowId::RemoteCode | RowId::RemoteStop
    )
}

fn overlap(a: Rect, b: Rect) -> Option<Rect> {
    let (left, top) = (a.x.max(b.x), a.y.max(b.y));
    let (right, bottom) = (a.right().min(b.right()), a.bottom().min(b.bottom()));
    (right > left && bottom > top).then(|| Rect::new(left, top, right - left, bottom - top))
}

struct Builder<'a> {
    panel: &'a SettingsPanel,
    viewport: Rect,
    items: Vec<PanelItem>,
}

/// What `Builder::push` is told of an item besides its place and what it is.
#[derive(Default)]
struct Spec {
    name: String,
    value: String,
    role: Option<PanelRole>,
    part: Option<Part>,
    focused: bool,
    disabled: bool,
}

impl Builder<'_> {
    fn push(&mut self, id: i32, rect: Rect, scrolls: bool, kind: PanelItemKind, spec: Spec) {
        let held = |part: Option<Part>, now: Option<Part>| part.is_some() && part == now;
        self.items.push(PanelItem {
            id,
            rect: rect.into(),
            visible: if scrolls {
                overlap(rect, self.viewport).map(Into::into)
            } else {
                Some(rect.into())
            },
            scrolls,
            kind,
            name: spec.name,
            value: spec.value,
            role: spec.role,
            enabled: !spec.disabled,
            focused: spec.focused,
            hovered: held(spec.part, self.panel.hot),
            pressed: held(spec.part, self.panel.pressed),
        });
    }

    /// A text that is only painted.
    fn text(&mut self, id: i32, rect: Rect, text: &str, style: PanelTextStyle) {
        let kind = PanelItemKind::Text {
            text: text.to_owned(),
            style,
        };
        self.push(id, rect, true, kind, Spec::default());
    }

    fn row(&mut self, i: usize, row: &Row) {
        let panel = self.panel;
        let first = first_number(row);
        let focused = panel.focus == Stop::Row(i);
        let r = panel.control_rect(i);
        let label = row.label.to_owned();
        if let Some(heading) = row.id.heading() {
            self.text(
                first + HEADING,
                panel.heading_rect(i),
                by_id(heading),
                PanelTextStyle::Heading,
            );
        }
        // The highlight of a switch lies under its texts.
        if let Control::Switch { on } = row.control {
            let pill = Rect::new(
                r.right() - SWITCH_W,
                panel.switch_center(i) - SWITCH_H / 2.0,
                SWITCH_W,
                SWITCH_H,
            );
            let spec = Spec {
                name: label.clone(),
                role: Some(PanelRole::CheckBox),
                part: Some(Part::Toggle(i)),
                focused,
                ..Spec::default()
            };
            let kind = PanelItemKind::Toggle {
                on,
                pill: pill.into(),
            };
            self.push(first + TOGGLE, r, true, kind, spec);
        }
        self.text(
            first + LABEL,
            panel.label_rect(i),
            row.label,
            PanelTextStyle::Label,
        );
        if let Some(hint) = row.hint_text() {
            self.text(first + HINT, panel.hint_rect(i), hint, PanelTextStyle::Note);
        }
        match &row.control {
            Control::Switch { .. } | Control::Info { .. } => {}
            Control::Stepper { options, selected } => {
                let shown = options.get(*selected).cloned().unwrap_or_default();
                self.stepper(first, i, row, shown);
            }
            Control::Segmented {
                options, selected, ..
            } => {
                self.field(first, r, focused);
                for (j, option) in options.iter().enumerate() {
                    let Some(rect) = panel.segment_rect(i, j) else {
                        continue;
                    };
                    let spec = Spec {
                        name: format!("{label}, {option}"),
                        role: Some(PanelRole::Radio),
                        part: Some(Part::Segment(i, j)),
                        disabled: row.is_disabled(j),
                        ..Spec::default()
                    };
                    let kind = PanelItemKind::Segment {
                        text: option.clone(),
                        selected: j == *selected,
                    };
                    self.push(first + SEGMENT + j as i32, rect, true, kind, spec);
                }
            }
            Control::Action {
                value,
                button,
                enabled,
            } => {
                self.field(first, r, focused);
                let face = SettingsPanel::action_button(r);
                if !value.is_empty() {
                    let rect = Rect::new(r.x + 14.0, r.y, r.w - face.w - 14.0, r.h);
                    let kind = PanelItemKind::Value {
                        text: value.clone(),
                        centered: false,
                    };
                    self.push(first + VALUE, rect, true, kind, Spec::default());
                }
                let spec = Spec {
                    name: if is_remote(row.id) {
                        (*button).to_owned()
                    } else {
                        format!("{label}, {button}")
                    },
                    value: row.detail.clone().unwrap_or_else(|| value.clone()),
                    role: Some(PanelRole::Button),
                    part: Some(Part::Next(i)),
                    disabled: !enabled,
                    ..Spec::default()
                };
                let kind = PanelItemKind::Action {
                    text: (*button).to_owned(),
                };
                self.push(first + ACTION, face, true, kind, spec);
            }
        }
    }

    fn field(&mut self, first: i32, rect: Rect, focused: bool) {
        let spec = Spec {
            focused,
            ..Spec::default()
        };
        self.push(first + FIELD, rect, true, PanelItemKind::Field, spec);
    }

    /// The arrows with the value between them, in the order VoiceOver reads them.
    fn stepper(&mut self, first: i32, i: usize, row: &Row, shown: String) {
        let r = self.panel.control_rect(i);
        self.field(first, r, self.panel.focus == Stop::Row(i));
        let arrow = SETTINGS_CONTROL_H;
        let reading = shown.clone();
        let side = |this: &mut Self, next: bool| {
            let (word, part, number) = if next {
                (Key::NextValue, Part::Next(i), NEXT)
            } else {
                (Key::PreviousValue, Part::Previous(i), PREVIOUS)
            };
            let x = if next { r.right() - arrow } else { r.x };
            let spec = Spec {
                name: format!("{}, {}", row.label, text(word)),
                value: reading.clone(),
                role: Some(PanelRole::Button),
                part: Some(part),
                ..Spec::default()
            };
            this.push(
                first + number,
                Rect::new(x, r.y, arrow, r.h),
                true,
                PanelItemKind::Arrow { next },
                spec,
            );
        };
        side(self, false);
        let spec = Spec {
            name: row.label.to_owned(),
            value: shown.clone(),
            role: Some(PanelRole::Text),
            ..Spec::default()
        };
        let kind = PanelItemKind::Value {
            text: shown,
            centered: true,
        };
        let middle = Rect::new(r.x + arrow, r.y, r.w - 2.0 * arrow, r.h);
        self.push(first + STEPPER_VALUE, middle, true, kind, spec);
        side(self, true);
    }

    /// A row that only informs: what is read to VoiceOver comes last, after what can be pressed.
    fn info(&mut self, i: usize, row: &Row, value: &str) {
        let panel = self.panel;
        let spec = Spec {
            name: row.label.to_owned(),
            value: value.to_owned(),
            role: Some(PanelRole::Text),
            ..Spec::default()
        };
        let rect = panel.control_rect(i);
        let kind = match &panel.remote_qr {
            Some(matrix) if row.id == RowId::RemoteQr => PanelItemKind::Qr {
                size: matrix.len() as u32,
                modules: matrix.iter().flatten().copied().collect(),
            },
            _ => PanelItemKind::Text {
                text: value.to_owned(),
                style: PanelTextStyle::Note,
            },
        };
        self.push(first_number(row) + INFO, rect, true, kind, spec);
    }
}

pub(super) fn of(panel: &SettingsPanel) -> PanelScene {
    let title = by_id(panel.kind.title());
    let viewport = Rect::new(
        0.0,
        SETTINGS_HEADER_H,
        SETTINGS_W,
        viewport_height(panel.height),
    );
    let mut b = Builder {
        panel,
        viewport,
        items: Vec::new(),
    };
    let heading = Rect::new(SETTINGS_PAD, 18.0, 220.0, 36.0);
    let kind = PanelItemKind::Text {
        text: title.to_owned(),
        style: PanelTextStyle::Title,
    };
    b.push(TITLE, heading, false, kind, Spec::default());
    let spec = Spec {
        name: text(Key::SettingsClose).to_owned(),
        role: Some(PanelRole::Button),
        part: Some(Part::Close),
        focused: panel.focus == Stop::Close,
        ..Spec::default()
    };
    b.push(
        CLOSE,
        SettingsPanel::close_rect(),
        false,
        PanelItemKind::Close,
        spec,
    );
    for (i, row) in panel.rows().iter().enumerate() {
        b.row(i, row);
    }
    if panel.kind.has_footnote() {
        b.text(
            FOOTNOTE,
            panel.footnote_rect(),
            by_id("settings_footnote"),
            PanelTextStyle::Note,
        );
    }
    for (i, row) in panel.rows().iter().enumerate() {
        if let Control::Info { value } = &row.control {
            b.info(i, row, value);
        }
    }
    PanelScene {
        items: b.items,
        viewport: viewport.into(),
        scroll: panel.scroll.into(),
        max_scroll: panel.max_scroll().into(),
        focus_visible: panel.focus_visible,
        title: title.to_owned(),
    }
}
