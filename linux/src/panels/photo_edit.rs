//! The photo editor in the Linux app: the panel in the side slot and the crop frame over the picture. What it shows
//! and does is the core's (`lanterna_core::panels::photo_edit`); this runs its requests on the player's queue, gives
//! it the answers back, draws it and forwards the input.

pub(crate) mod crop;
pub(crate) mod draw;
pub(crate) mod geometry;
pub(crate) mod icons;
pub(crate) mod input;
mod open;
mod picture;
mod place;

pub(crate) use open::{open_from_desktop, step_from_desktop};

use std::rc::Rc;
use std::time::Instant;

use gtk::{gio, glib};
use lanterna_core::image::save::{EditError, Saved};
use lanterna_core::panels::photo_edit::{
    EditAnswer, EditFlow, EditOpening, EditPanel, HistogramThread, PartId, SessionId,
};
use lanterna_core::{EditEnd, EditStart, EditState};

use crate::app::state::Inner;

/// Something the player says about the editor.
#[derive(Debug, Clone)]
pub enum EditNews {
    /// The answer to `edit_begin`.
    Begun(SessionId, Result<(EditStart, EditState), EditError>),
    /// What came of the requests of the panel.
    Answer(SessionId, EditAnswer),
    /// Where the picture lies on the surface now, read on the player's queue.
    Picture(SessionId, Option<[f64; 4]>),
    /// The picture was read, so that its automatic values can be asked for, or it could not be.
    Ready(Result<(), EditError>),
    Saved(Result<Saved, EditError>),
    Ended(EditEnd),
}

/// What waits for the editor to close.
pub(crate) type Next = Box<dyn FnOnce(&Rc<Inner>)>;

/// The editor as the layer shows it: the model of the panel and what only the drawing needs. It stays in the layer
/// while the panel fades out.
pub struct EditUi {
    pub panel: EditPanel,
    pub height: f32,
    /// The part whose name is shown beside it.
    pub tip: Option<PartId>,
    /// The crop frame is being dragged: the lines at the thirds show.
    pub framing: bool,
    /// Pixels of the picture surface per dip.
    pub scale: f64,
    /// The editor is over: the panel only fades out, and the frame is gone.
    pub closed: bool,
}

/// The editor on the side of the app. It exists while the panel is open.
pub(crate) struct Editing {
    pub(crate) session: SessionId,
    pub(crate) flow: EditFlow,
    pub(crate) next: Option<Next>,
    pub(crate) histogram: HistogramThread,
    /// The place of the picture is read again until then: the player reports a new size or zoom a little later.
    pub(crate) follow_until: Instant,
    pub(crate) follow_timer: Option<glib::SourceId>,
    /// A read of the place of the picture is on its way.
    pub(crate) picture_asked: bool,
    /// The part whose name shows under the pointer after a moment.
    pub(crate) tip_for: Option<PartId>,
    pub(crate) tip_timer: Option<glib::SourceId>,
    pub(crate) keys_timer: Option<glib::SourceId>,
    /// The save dialog of a copy, while it is open.
    pub(crate) choosing: Option<gio::Cancellable>,
    /// The last press on the panel, to tell a double click.
    pub(crate) last_press: Option<input::LastPress>,
}

impl Editing {
    fn new(session: SessionId) -> Self {
        Self {
            session,
            flow: EditFlow::new(),
            next: None,
            histogram: HistogramThread::default(),
            follow_until: Instant::now(),
            follow_timer: None,
            picture_asked: false,
            tip_for: None,
            tip_timer: None,
            keys_timer: None,
            choosing: None,
            last_press: None,
        }
    }
}

/// The editor as a field of the app.
#[derive(Default)]
pub(crate) struct PhotoEdit {
    /// The session `edit_begin` was asked for and has not answered.
    pub(crate) opening: EditOpening,
    pub(crate) open: Option<Editing>,
    /// The shape the pointer was last given over the picture.
    pub(crate) cursor: Option<lanterna_core::panels::photo_edit::PictureCursor>,
}

#[cfg(test)]
mod tests;
