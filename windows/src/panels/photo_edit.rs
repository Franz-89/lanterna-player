//! The photo editor in the Windows app: the panel in the overlay slot and the crop frame over the picture. What it
//! shows and does is the core's (`lanterna_core::panels::photo_edit`); this runs its requests on the engine worker,
//! gives it the state back, draws it and forwards the input.

mod crop;
mod draw;
mod icons;
mod input;
mod open;
mod picture;
mod ui_edit;

use std::time::Instant;

use lanterna_core::image::save::{EditError, Saved};
use lanterna_core::panels::photo_edit::{
    EditAnswer, EditFlow, EditOpening, EditPanel, HistogramThread, PartId, SessionId,
};
use lanterna_core::{EditEnd, EditStart, EditState};

use crate::app::App;

pub(crate) use crop::CropLayer;
pub(crate) use draw::draw;
pub use ui_edit::EditUi;

/// Something the player says about the editor.
#[derive(Debug, Clone)]
pub enum EditNews {
    /// The answer to `edit_begin`.
    Begun(SessionId, Result<(EditStart, EditState), EditError>),
    Answer(SessionId, EditAnswer),
    /// The picture was read, so that its automatic values can be asked for, or it could not be.
    Ready(Result<(), EditError>),
    Saved(Result<Saved, EditError>),
    Ended(EditEnd),
}

/// What waits for the editor to close.
type Next = Box<dyn FnOnce(&mut App)>;

/// The editor on the side of the app. It exists while the panel is open.
pub(crate) struct Editing {
    session: SessionId,
    flow: EditFlow,
    histogram: HistogramThread,
    next: Option<Next>,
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
    fn new(session: SessionId) -> Self {
        Self {
            session,
            flow: EditFlow::new(),
            histogram: HistogramThread::default(),
            next: None,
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
    opening: EditOpening,
    open: Option<Editing>,
}

#[cfg(test)]
pub(crate) mod tests;
