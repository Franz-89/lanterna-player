//! The panel of the photo editor, and the frame of the crop over the picture. Everything but the painting: what is
//! listed, where it is, what the pointer and the keys do, and what a screen reader says.
//!
//! - [`EditPanel`] knows no player. The app gives it what the session says ([`EditPanel::set_state`]), forwards the
//!   input, runs the [`EditRequest`]s it gets back in their order, then gives it the new state.
//! - [`EditPanel::parts`] is all there is to paint and to describe, in the order of the Tab key.
//! - The picture takes part too ([`EditPanel::picture_down`] and its like): the frame of the crop
//!   ([`EditPanel::crop_frame`]) and the click on a gray point. The app says where the picture lies with
//!   [`EditPanel::set_picture`].
//! - A drag is one step to undo: `BeginGesture`, any number of `Set`, `Commit`. So is a run of key presses on one
//!   part: it ends with the next other input, or when the app calls [`EditPanel::settle`] [`KEY_RUN`] after the last
//!   key ([`EditPanel::settles`] says whether one is open).
//! - Questions are pages of the panel ([`Page`]), never dialogs of the system.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use super::settings::{NoteHeights, PanelTexts};
use super::{clamp_scroll, inner_width};
use crate::controls::Rect;
use crate::engine::player::{EditSave, EditStart, EditState};
use crate::image::edit::{Adjustments, Crop, Curve, Histogram, Ratio};
use crate::image::save::{Dropped, EditError, Refusal};

mod actions;
mod flow;
mod focus;
mod frame;
mod graph;
mod keyboard;
mod layout;
mod parts;
mod picture;
mod place;
mod pointer;
mod shape;
mod sliders;
mod view;
mod words;

pub use flow::{
    EditAnswer, EditFlow, EditHold, EditKeyDown, EditOpening, EditQueue, EditTodo, HistogramThread,
    KeyUse, SessionId, begin_edit,
};
pub use frame::{CropFrame, Grab, Handle, PictureCursor};
pub use keyboard::{EditKey, KeyPress};
pub use parts::{
    Channel, DrawnCurve, EditIcon, Graph, PartId, PartKind, PartView, SliderRange, Tab,
};
pub use place::{PICTURE_FOLLOW, PICTURE_FOLLOW_EVERY, TIP_H, TIP_PAD, picture_width, tip_rect};
pub use shape::{CropShape, Line};
pub use view::{Spoken, newly_spoken};
pub use words::{dropped_id, error_id, refusal_id, saved_text};

use pointer::{Click, Held};

/// How long after the last key a run of key presses ends.
pub const KEY_RUN: Duration = Duration::from_millis(800);
/// Least height of a wrapped text.
const NOTE_MIN_H: f32 = 18.0;

/// What the app does for the panel, on [`Player`](crate::Player) unless it says otherwise.
#[derive(Debug, Clone, PartialEq)]
pub enum EditRequest {
    /// `edit_set`.
    Set(Adjustments),
    /// `edit_begin_gesture`.
    BeginGesture,
    /// `edit_commit`.
    Commit,
    /// `edit_undo`; in the middle of a gesture it drops the gesture.
    Undo,
    /// `edit_redo`.
    Redo,
    /// `edit_reset`.
    Reset,
    /// `edit_auto_white`.
    AutoWhite,
    /// `edit_enhance`.
    Enhance,
    /// `edit_compare`.
    Compare(bool),
    /// `edit_crop_tool`.
    CropTool(bool),
    /// The next click on the picture picks the gray point, or no longer does: the pointer over it changes.
    PickGray(bool),
    /// `edit_white_at`, 0 to 1 across and down the picture.
    WhiteAt(f64, f64),
    /// `edit_will_lack`, whose answer goes to [`EditPanel::ask_overwrite`].
    AskLosses,
    /// `edit_save`. The end of the save, also of one that did not start, goes to [`EditPanel::save_finished`].
    Save(EditSave),
    /// `edit_save_to`: the file the user chose in the app's save dialog ([`EditFlow::save_to`]).
    SaveTo(PathBuf),
    /// `edit_cancel_save`.
    CancelSave,
    /// `edit_end`, and the panel closes.
    Close,
}

/// A question in place of the adjustments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    /// Before the original is replaced.
    Overwrite,
    /// Before changes that were not saved are lost.
    Close,
}

impl Page {
    const fn buttons(self) -> [PartId; 3] {
        match self {
            Page::Overwrite => [
                PartId::PageOverwrite,
                PartId::PageSaveCopy,
                PartId::PageBack,
            ],
            Page::Close => [PartId::PageSaveCopy, PartId::PageDiscard, PartId::PageBack],
        }
    }
}

/// A wrapped text with its measured height.
#[derive(Debug, Clone, PartialEq)]
struct Note {
    id: PartId,
    text: String,
    height: f32,
}

/// The crop the user made, and the one the shape and the angle left of it. Choosing another shape or going back to
/// a smaller angle starts from the first, so that nothing is lost on the way.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Wish {
    wanted: Crop,
    made: Crop,
}

pub struct EditPanel {
    texts: PanelTexts,
    heights: NoteHeights,
    notes: Vec<Note>,
    /// The size of the photo, upright, before its turns.
    source: (u32, u32),
    can_overwrite: Result<(), Refusal>,
    state: EditState,
    histogram: Option<Arc<Histogram>>,
    /// The bars of each channel, in the order of [`Channel::ALL`].
    bars: [Arc<[f32]>; 4],
    height: f32,
    scroll: f32,
    tab: Tab,
    page: Option<Page>,
    dropped: Vec<Dropped>,
    /// Where the keyboard and the scrolling were before the page.
    back: Option<(PartId, f32)>,
    message: Option<&'static str>,
    /// The editor closes when the save that runs is done.
    closing: bool,
    channel: Channel,
    /// The selected point of the curve.
    point: Option<usize>,
    /// The shape that is kept; `None` for a free crop.
    ratio: Option<Ratio>,
    portrait: bool,
    wish: Option<Wish>,
    picking: bool,
    /// The picture on the surface and the scale of the screen.
    picture: Option<([f64; 4], f64)>,
    held: Held,
    /// The adjustments when the gesture of the pointer began.
    gesture: Option<Adjustments>,
    /// The part a run of key presses is on.
    run: Option<PartId>,
    last_click: Option<Click>,
    pointer: Option<(f32, f32)>,
    hover: Option<PartId>,
    focus: PartId,
    /// The ring shows only once the keyboard has been used.
    pub focus_visible: bool,
}

impl EditPanel {
    /// The panel of the session `start` opened, `height` tall. It opens on the light, so the crop tool is off.
    pub fn new(start: &EditStart, state: EditState, height: f32, texts: PanelTexts) -> Self {
        let turned = state.adjustments.turned_size(start.size.0, start.size.1);
        let mut panel = Self {
            texts,
            heights: NoteHeights::default(),
            notes: Vec::new(),
            source: start.size,
            can_overwrite: start.can_overwrite,
            state,
            histogram: None,
            bars: std::array::from_fn(|_| Arc::from([])),
            height: 0.0,
            scroll: 0.0,
            tab: Tab::Light,
            page: None,
            dropped: Vec::new(),
            back: None,
            message: None,
            closing: false,
            channel: Channel::All,
            point: None,
            ratio: None,
            portrait: turned.1 > turned.0,
            wish: None,
            picking: false,
            picture: None,
            held: Held::Nothing,
            gesture: None,
            run: None,
            last_click: None,
            pointer: None,
            hover: None,
            focus: PartId::TabLight,
            focus_visible: false,
        };
        panel.measure();
        panel.set_height(height);
        panel
    }

    /// What the session says now ([`Player::edit_state`](crate::Player::edit_state)): after the requests of an
    /// input, and whenever the player reports something.
    pub fn set_state(&mut self, state: EditState) {
        // A turn undone by the history takes the shape along.
        if (state.adjustments.turns ^ self.state.adjustments.turns) & 1 == 1 {
            self.portrait = !self.portrait;
        }
        self.state = state;
        if !self.crop_has_shape() {
            self.ratio = None;
        }
        self.keep_valid();
    }

    /// The histogram of the edited picture. It is drawn on the curves only: [`EditPanel::wants_histogram`].
    pub fn set_histogram(&mut self, histogram: Option<Arc<Histogram>>) {
        let same = match (&self.histogram, &histogram) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.bars = graph::bars(histogram.as_deref());
            self.histogram = histogram;
        }
    }

    /// The histogram is on screen, so it is worth working it out after a change.
    pub fn wants_histogram(&self) -> bool {
        self.tab == Tab::Curves && self.page.is_none()
    }

    pub fn set_height(&mut self, height: f32) {
        self.height = if height.is_finite() {
            height.max(0.0)
        } else {
            0.0
        };
        self.scroll_by(0.0);
        self.show_focus();
    }

    /// The interface language or the scale of the texts changed.
    pub fn texts_changed(&mut self) {
        self.keep_valid();
    }

    /// The save ended, with `error` when the picture was not saved. `state` is the one after it.
    pub fn save_finished(
        &mut self,
        state: EditState,
        error: Option<&EditError>,
    ) -> Vec<EditRequest> {
        let closing = std::mem::take(&mut self.closing) && error.is_none();
        self.message = error.map(error_id);
        self.set_state(state);
        if closing {
            self.request_close()
        } else {
            Vec::new()
        }
    }

    /// The save that was asked for was given up before it began (the save dialog was cancelled): the
    /// editor goes on as before, stays open and says nothing.
    pub(super) fn save_dropped(&mut self) {
        self.closing = false;
        self.state.saving = false;
        self.keep_valid();
    }

    /// Asks before the original is replaced: the answer to [`EditRequest::AskLosses`].
    pub fn ask_overwrite(&mut self, lost: Result<Vec<Dropped>, EditError>) {
        if self.page.is_some() || self.state.saving {
            return;
        }
        match lost {
            Ok(dropped) => {
                self.dropped = dropped;
                self.open_page(Page::Overwrite);
            }
            Err(error) => {
                self.message = Some(error_id(&error));
                self.keep_valid();
            }
        }
    }

    pub fn tab(&self) -> Tab {
        self.tab
    }

    pub fn page(&self) -> Option<Page> {
        self.page
    }

    /// The next click on the picture picks the gray point.
    pub fn picking_gray(&self) -> bool {
        self.picking
    }

    /// The area that scrolls.
    pub fn viewport(&self) -> Rect {
        self.layout().viewport
    }

    /// The top of the fixed footer, for the line above it; `None` when it scrolls or there is none.
    pub fn footer_top(&self) -> Option<f32> {
        self.layout().footer
    }

    pub fn scroll(&self) -> f32 {
        self.scroll
    }

    pub fn max_scroll(&self) -> f32 {
        self.layout().max_scroll()
    }

    /// Scrolls down by `delta`, as the wheel does ([`WHEEL_STEP`](super::WHEEL_STEP) for a notch). Not in the
    /// middle of a drag.
    pub fn wheel(&mut self, delta: f32) {
        if self.gesture.is_none() && delta.is_finite() {
            self.scroll_by(delta);
            // Another part may lie under the pointer now.
            self.hover = self.pointer.and_then(|(x, y)| self.hit(x, y));
        }
    }

    fn scroll_by(&mut self, delta: f32) {
        self.scroll = clamp_scroll(self.scroll, delta, self.max_scroll());
    }

    /// After a change of what is shown: the texts are measured, and nothing points at what is gone.
    fn keep_valid(&mut self) {
        let points = self.curve(self.channel).points.len();
        self.point = self.point.filter(|i| *i < points);
        self.measure();
        self.scroll_by(0.0);
        self.keep_focus();
        self.hover = self.pointer.and_then(|(x, y)| self.hit(x, y));
    }

    fn note(&self, id: PartId) -> Option<&Note> {
        self.notes.iter().find(|note| note.id == id)
    }

    /// Makes the wrapped texts of the moment, with their heights.
    fn measure(&mut self) {
        let text = self.texts.text;
        let mut notes: Vec<(PartId, String)> = Vec::new();
        match self.page {
            Some(Page::Overwrite) => {
                notes.push((PartId::PageText, text("edit_overwrite_detail").to_owned()));
                if !self.dropped.is_empty() {
                    notes.push((PartId::Losses, words::losses(&text, &self.dropped)));
                }
            }
            Some(Page::Close) => {
                notes.push((PartId::PageText, text("edit_unsaved_detail").to_owned()));
            }
            None => {
                if self.picking {
                    notes.push((PartId::PickGrayHint, text("edit_pick_gray_hint").to_owned()));
                }
                if let Err(why) = self.can_overwrite {
                    notes.push((PartId::Refusal, text(refusal_id(why)).to_owned()));
                }
                if let Some(message) = self.message {
                    notes.push((PartId::Message, text(message).to_owned()));
                }
            }
        }
        let (width, setting) = (inner_width(), (self.texts.setting)());
        let note_height = &self.texts.note_height;
        let heights = &mut self.heights;
        self.notes = notes
            .into_iter()
            .map(|(id, text)| {
                let height = heights.get(&text, width, setting, || note_height(&text, width));
                Note {
                    id,
                    height: (height + 2.0).max(NOTE_MIN_H),
                    text,
                }
            })
            .collect();
    }

    fn curve(&self, channel: Channel) -> &Curve {
        let a = &self.state.adjustments;
        match channel {
            Channel::All => &a.master,
            Channel::Red => &a.red,
            Channel::Green => &a.green,
            Channel::Blue => &a.blue,
        }
    }

    /// The adjustments with the edited curve replaced.
    fn with_curve(&self, curve: Curve) -> Adjustments {
        let mut a = self.state.adjustments.clone();
        *match self.channel {
            Channel::All => &mut a.master,
            Channel::Red => &mut a.red,
            Channel::Green => &mut a.green,
            Channel::Blue => &mut a.blue,
        } = curve;
        a
    }
}

#[cfg(test)]
mod tests;
