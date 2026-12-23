//! Where the parts are. The header, the tabs and the footer stay; the adjustments between them scroll. In a panel too
//! low for that the footer scrolls with them.

use super::{EditPanel, Page, PartId, Tab};
use crate::controls::Rect;
use crate::panels::{close_rect, inner_width};
use crate::theme::{SETTINGS_CONTROL_H, SETTINGS_HEADER_H, SETTINGS_PAD, SETTINGS_W};

const TABS_H: f32 = 52.0;
/// Between what is fixed and what scrolls.
const VIEW_GAP: f32 = 10.0;
/// Least height of the adjustments with a fixed footer.
const VIEW_MIN: f32 = 96.0;
/// Between two parts of one group, and between two groups.
const GAP: f32 = 8.0;
const GROUP_GAP: f32 = 14.0;
/// Between the choices of a group.
const SEGMENT_GAP: f32 = 4.0;
const SEGMENT_H: f32 = 36.0;
const LABEL_H: f32 = 22.0;
/// The name and the value of a slider, and the room of its line under them.
const SLIDER_NAME_H: f32 = 22.0;
const SLIDER_LINE_H: f32 = 28.0;
/// From the ends of the line to the edges of the part, for the knob.
const KNOB_ROOM: f32 = 8.0;
const GRAPH_H: f32 = 232.0;
const GRAPH_ROOM: f32 = 8.0;
const FOOTER_BOTTOM: f32 = 16.0;

/// Where a part is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Place {
    pub(super) id: PartId,
    /// In panel coordinates, scrolled.
    pub(super) rect: Rect,
    /// It moves with the scrolling and is cut by the viewport.
    pub(super) scrolled: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Layout {
    pub(super) places: Vec<Place>,
    /// What scrolls shows here.
    pub(super) viewport: Rect,
    pub(super) content_height: f32,
    /// The top of the fixed footer.
    pub(super) footer: Option<f32>,
}

/// What `a` and `b` share.
pub(super) fn overlap(a: Rect, b: Rect) -> Option<Rect> {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    let (right, bottom) = (a.right().min(b.right()), a.bottom().min(b.bottom()));
    (right > x && bottom > y).then(|| Rect::new(x, y, right - x, bottom - y))
}

/// Parts under each other, from 0 down.
struct Column {
    places: Vec<(PartId, Rect)>,
    y: f32,
}

impl Column {
    fn new(top: f32) -> Self {
        Self {
            places: Vec::new(),
            y: top,
        }
    }

    fn space(&mut self, h: f32) {
        self.y += h;
    }

    /// Parts side by side, as many as `columns` in a row, all of one size.
    fn grid(&mut self, ids: &[PartId], columns: usize, gap: f32, h: f32) {
        let columns = columns.max(1);
        let w = (inner_width() - gap * (columns - 1) as f32) / columns as f32;
        for (i, row) in ids.chunks(columns).enumerate() {
            if i > 0 {
                self.space(gap);
            }
            for (j, id) in row.iter().enumerate() {
                let x = SETTINGS_PAD + (w + gap) * j as f32;
                self.places.push((*id, Rect::new(x, self.y, w, h)));
            }
            self.y += h;
        }
    }

    fn one(&mut self, id: PartId, h: f32) {
        self.grid(&[id], 1, 0.0, h);
    }

    fn sliders(&mut self, ids: &[PartId]) {
        for (i, id) in ids.iter().enumerate() {
            if i > 0 {
                self.space(GAP);
            }
            self.one(*id, SLIDER_NAME_H + SLIDER_LINE_H);
        }
    }

    fn buttons(&mut self, ids: &[PartId]) {
        self.grid(ids, ids.len(), GAP, SETTINGS_CONTROL_H);
    }
}

pub(super) const TABS: [PartId; 5] = [
    PartId::TabCrop,
    PartId::TabLight,
    PartId::TabColor,
    PartId::TabCurves,
    PartId::TabEffects,
];

pub(super) const SHAPES: [PartId; 6] = [
    PartId::ShapeFree,
    PartId::ShapeOriginal,
    PartId::ShapeSquare,
    PartId::ShapeFourThree,
    PartId::ShapeThreeTwo,
    PartId::ShapeSixteenNine,
];

pub(super) const ORIENTATIONS: [PartId; 2] = [PartId::Landscape, PartId::Portrait];

pub(super) const CHANNELS: [PartId; 4] = [
    PartId::ChannelAll,
    PartId::ChannelRed,
    PartId::ChannelGreen,
    PartId::ChannelBlue,
];

pub(super) const EFFECTS: [PartId; 6] = [
    PartId::EffectNone,
    PartId::EffectBlackWhite,
    PartId::EffectSepia,
    PartId::EffectWarm,
    PartId::EffectCool,
    PartId::EffectVintage,
];

/// The line of a slider with this rectangle.
pub(super) fn slider_track(part: Rect) -> Rect {
    Rect::new(
        part.x + KNOB_ROOM,
        part.y + SLIDER_NAME_H + SLIDER_LINE_H / 2.0,
        part.w - 2.0 * KNOB_ROOM,
        0.0,
    )
}

/// Where a slider with this rectangle takes the pointer: around its line, not on its name.
pub(super) fn slider_grip(part: Rect) -> Rect {
    Rect::new(part.x, part.y + SLIDER_NAME_H, part.w, SLIDER_LINE_H)
}

/// The square of the curves in the graph with this rectangle.
pub(super) fn graph_plot(part: Rect) -> Rect {
    part.inflate(-GRAPH_ROOM, -GRAPH_ROOM)
}

impl EditPanel {
    /// The height of the wrapped text `id`, 0 when there is none now.
    fn note_h(&self, id: PartId) -> f32 {
        self.note(id).map_or(0.0, |note| note.height)
    }

    fn content(&self) -> Column {
        let mut c = Column::new(0.0);
        match self.tab {
            Tab::Crop => {
                c.one(PartId::ShapeLabel, LABEL_H);
                c.grid(&SHAPES, 3, SEGMENT_GAP, SEGMENT_H);
                c.space(GAP);
                c.grid(&ORIENTATIONS, 2, SEGMENT_GAP, SEGMENT_H);
                c.space(GROUP_GAP);
                c.sliders(&[PartId::Straighten]);
                c.space(GROUP_GAP);
                c.buttons(&[PartId::TurnLeft, PartId::TurnRight, PartId::Mirror]);
            }
            Tab::Light => {
                c.buttons(&[PartId::Enhance]);
                c.space(GROUP_GAP);
                c.sliders(&[
                    PartId::Exposure,
                    PartId::Contrast,
                    PartId::Highlights,
                    PartId::Shadows,
                ]);
            }
            Tab::Color => {
                c.buttons(&[PartId::AutoWhite, PartId::PickGray]);
                if self.picking {
                    c.space(GAP);
                    c.one(PartId::PickGrayHint, self.note_h(PartId::PickGrayHint));
                }
                c.space(GROUP_GAP);
                c.sliders(&[PartId::Temperature, PartId::Tint, PartId::Saturation]);
            }
            Tab::Curves => {
                c.grid(&CHANNELS, 4, SEGMENT_GAP, SEGMENT_H);
                c.space(GAP);
                c.one(PartId::Graph, GRAPH_H);
                c.space(GAP);
                c.buttons(&[PartId::RemovePoint, PartId::ResetCurve]);
                c.space(GROUP_GAP);
                c.one(PartId::LevelsLabel, LABEL_H);
                c.sliders(&[PartId::Black, PartId::Midtones, PartId::White]);
            }
            Tab::Effects => {
                c.grid(&EFFECTS, 3, SEGMENT_GAP, SEGMENT_H);
                c.space(GROUP_GAP);
                c.sliders(&[PartId::EffectAmount, PartId::Vignette]);
            }
        }
        c.space(GAP);
        c
    }

    fn page_content(&self, page: Page) -> Column {
        let mut c = Column::new(0.0);
        for id in [PartId::PageText, PartId::Losses] {
            if self.note(id).is_some() {
                c.one(id, self.note_h(id));
                c.space(GROUP_GAP);
            }
        }
        for (i, id) in page.buttons().iter().enumerate() {
            if i > 0 {
                c.space(GAP);
            }
            c.one(*id, SETTINGS_CONTROL_H);
        }
        c.space(GAP);
        c
    }

    fn footer(&self) -> Column {
        let mut c = Column::new(GAP + 4.0);
        c.buttons(&[PartId::Undo, PartId::Redo, PartId::Reset, PartId::Compare]);
        c.space(GAP);
        if self.state.saving {
            c.buttons(&[PartId::Saving, PartId::CancelSave]);
        } else {
            c.buttons(&[PartId::SaveCopy, PartId::Overwrite]);
        }
        for id in [PartId::Refusal, PartId::Message] {
            if self.note(id).is_some() {
                c.space(GAP);
                c.one(id, self.note_h(id));
            }
        }
        c.space(FOOTER_BOTTOM);
        c
    }

    pub(super) fn layout(&self) -> Layout {
        let mut places = vec![Place {
            id: PartId::Title,
            rect: Rect::new(
                SETTINGS_PAD,
                18.0,
                close_rect(SETTINGS_W).x - SETTINGS_PAD - GAP,
                36.0,
            ),
            scrolled: false,
        }];
        let fixed = |places: &mut Vec<Place>, column: Column, top: f32| {
            places.extend(column.places.into_iter().map(|(id, rect)| Place {
                id,
                rect: Rect::new(rect.x, rect.y + top, rect.w, rect.h),
                scrolled: false,
            }));
        };
        let (top, mut content, footer) = match self.page {
            Some(page) => (SETTINGS_HEADER_H, self.page_content(page), None),
            None => {
                places.push(Place {
                    id: PartId::Close,
                    rect: close_rect(SETTINGS_W),
                    scrolled: false,
                });
                let mut tabs = Column::new(SETTINGS_HEADER_H);
                tabs.grid(&TABS, TABS.len(), 0.0, TABS_H);
                fixed(&mut places, tabs, 0.0);
                let top = SETTINGS_HEADER_H + TABS_H + VIEW_GAP;
                (top, self.content(), Some(self.footer()))
            }
        };
        let mut bottom = self.height.max(top);
        let mut fixed_footer = None;
        if let Some(footer) = footer {
            if bottom - footer.y - top >= VIEW_MIN {
                bottom -= footer.y;
                fixed_footer = Some((bottom, footer));
            } else {
                let below = content.y;
                content.y += footer.y;
                content.places.extend(
                    footer
                        .places
                        .into_iter()
                        .map(|(id, r)| (id, Rect::new(r.x, r.y + below, r.w, r.h))),
                );
            }
        }
        let viewport = Rect::new(0.0, top, SETTINGS_W, bottom - top);
        let max = (content.y - viewport.h).max(0.0);
        let scroll = self.scroll.clamp(0.0, max);
        let content_height = content.y;
        places.extend(content.places.into_iter().map(|(id, rect)| Place {
            id,
            rect: Rect::new(rect.x, rect.y + top - scroll, rect.w, rect.h),
            scrolled: true,
        }));
        let footer = fixed_footer.map(|(at, column)| {
            fixed(&mut places, column, at);
            at
        });
        Layout {
            places,
            viewport,
            content_height,
            footer,
        }
    }
}

impl Layout {
    pub(super) fn max_scroll(&self) -> f32 {
        (self.content_height - self.viewport.h).max(0.0)
    }

    pub(super) fn place(&self, id: PartId) -> Option<&Place> {
        self.places.iter().find(|p| p.id == id)
    }
}
