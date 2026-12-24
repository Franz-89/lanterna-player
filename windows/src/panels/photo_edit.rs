//! The photo editor in the Windows app: the panel in the overlay slot and the crop frame over the picture. What it
//! shows and does is the core's (`lanterna_core::panels::photo_edit`); this runs its requests on the engine worker,
//! gives it the state back, draws it and forwards the input.

mod crop;
mod draw;
mod histogram;
mod icons;
mod input;
mod open;
mod picture;
mod requests;
mod ui_edit;

use std::sync::Arc;
use std::time::Instant;

use lanterna_core::image::edit::Histogram;
use lanterna_core::image::save::{Dropped, EditError, Saved};
use lanterna_core::panels::photo_edit::{EditPanel, PartId};
use lanterna_core::{EditEnd, EditStart, EditState};

use crate::app::App;

pub(crate) use crop::CropLayer;
pub(crate) use draw::draw;
pub use ui_edit::EditUi;

/// Number of an editing session of this run: an answer for another one is dropped.
pub(crate) type Session = u64;

/// Something the player says about the editor.
#[derive(Debug, Clone)]
pub enum EditNews {
    /// The answer to `edit_begin`.
    Begun(Session, Result<(EditStart, EditState), EditError>),
    /// The state after the requests up to the number.
    State(Session, u64, EditState),
    Losses(Session, Result<Vec<Dropped>, EditError>),
    /// A save did not start.
    NotSaved(Session, EditError),
    Histogram(Session, Option<Arc<Histogram>>),
    /// The picture was read, so that its automatic values can be asked for, or it could not be.
    Ready(Result<(), EditError>),
    Saved(Result<Saved, EditError>),
    Ended(EditEnd),
}

/// What waits for the editor to close.
type Next = Box<dyn FnOnce(&mut App)>;

/// What the pointer holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hold {
    Panel,
    Picture,
}

/// The editor on the side of the app. It exists while the panel is open.
pub(crate) struct Editing {
    session: Session,
    queue: Arc<requests::Queue>,
    /// The number of the last requests sent: an older state is not shown.
    sent: u64,
    /// The end of a save, until the state after it arrives.
    save_end: Option<Option<EditError>>,
    /// A save was asked for and has not ended.
    saving: bool,
    next: Option<Next>,
    histogram: Option<histogram::Worker>,
    wants_histogram: bool,
    hold: Option<Hold>,
    hovered: Option<PartId>,
    /// The panel needs the place of the picture on screen.
    on_picture: bool,
    /// The crop frame on screen: where it is, whether it has the keyboard and whether it is dragged.
    crop_shown: Option<([f64; 4], bool, bool)>,
    /// The place of the picture is read again until then: the player reports a new size or zoom a little later.
    follow_until: Instant,
    follow_timer: bool,
    /// The part whose name shows under the pointer after a moment.
    tip_for: Option<PartId>,
    /// The panel while there is no compositor to hold it.
    parked: Option<EditPanel>,
}

impl Editing {
    fn new(session: Session) -> Self {
        Self {
            session,
            queue: Arc::default(),
            sent: 0,
            save_end: None,
            saving: false,
            next: None,
            histogram: None,
            wants_histogram: false,
            hold: None,
            hovered: None,
            on_picture: false,
            crop_shown: None,
            follow_until: Instant::now(),
            follow_timer: false,
            tip_for: None,
            parked: None,
        }
    }
}

/// The editor as a field of the app.
#[derive(Default)]
pub(crate) struct PhotoEdit {
    last_session: Session,
    /// The session `edit_begin` was asked for and has not answered.
    opening: Option<Session>,
    open: Option<Editing>,
}

#[cfg(test)]
pub(crate) mod tests;
