//! The requests of the panel on their way to the player: in their order, off the main thread, and only the last of the
//! changes that piled up.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use super::EditRequest;
use crate::common::util::lock;
use crate::engine::player::{EditSave, EditState, Player};
use crate::error::Result;
use crate::image::edit::Histogram;
use crate::image::save::{Dropped, EditError};

/// Something the player answered, for [`EditFlow::hear`](super::EditFlow::hear).
#[derive(Debug, Clone)]
pub enum EditAnswer {
    /// The state after the requests up to the number.
    State(u64, EditState),
    Losses(std::result::Result<Vec<Dropped>, EditError>),
    /// A save did not start.
    NotSaved(EditError),
    Histogram(Option<Arc<Histogram>>),
}

#[derive(Debug, Default)]
struct Pending {
    requests: VecDeque<EditRequest>,
    /// Number of the last call of [`EditQueue::push`].
    sent: u64,
    /// The app was asked to run what waits.
    scheduled: bool,
}

/// The requests that were not run yet.
#[derive(Debug, Default)]
pub struct EditQueue(Mutex<Pending>);

impl EditQueue {
    /// Adds `requests` and gives their number, and whether the app has to be asked to run them.
    pub(super) fn push(&self, requests: Vec<EditRequest>) -> (u64, bool) {
        let mut pending = lock(&self.0);
        for request in requests {
            // A gesture begins and ends with requests of its own, so only the changes inside it are merged.
            if matches!(request, EditRequest::Set(_))
                && let Some(last @ EditRequest::Set(_)) = pending.requests.back_mut()
            {
                *last = request;
            } else {
                pending.requests.push_back(request);
            }
        }
        pending.sent += 1;
        let schedule = !std::mem::replace(&mut pending.scheduled, true);
        (pending.sent, schedule)
    }

    /// Everything that waits, with the number of the last of it.
    pub fn take(&self) -> (Vec<EditRequest>, u64) {
        let mut pending = lock(&self.0);
        pending.scheduled = false;
        (std::mem::take(&mut pending.requests).into(), pending.sent)
    }

    /// Runs what waits, in its order, then says how the session is. Not on the main thread.
    pub fn run(&self, player: &Player, say: &dyn Fn(EditAnswer)) {
        let (requests, sent) = self.take();
        for request in requests {
            if let Err(e) = run_one(player, request, say) {
                log::warn!("photo editor: {e}");
            }
        }
        if let Some(state) = player.edit_state() {
            say(EditAnswer::State(sent, state));
        }
    }
}

fn run_one(player: &Player, request: EditRequest, say: &dyn Fn(EditAnswer)) -> Result<()> {
    match request {
        EditRequest::Set(adjustments) => player.edit_set(adjustments)?,
        EditRequest::BeginGesture => player.edit_begin_gesture()?,
        EditRequest::Commit => player.edit_commit()?,
        EditRequest::Undo => drop(player.edit_undo()?),
        EditRequest::Redo => drop(player.edit_redo()?),
        EditRequest::Reset => drop(player.edit_reset()?),
        EditRequest::AutoWhite => drop(player.edit_auto_white()?),
        EditRequest::Enhance => drop(player.edit_enhance()?),
        EditRequest::Compare(on) => player.edit_compare(on)?,
        EditRequest::CropTool(open) => player.edit_crop_tool(open)?,
        EditRequest::WhiteAt(x, y) => drop(player.edit_white_at(x, y)?),
        EditRequest::AskLosses => say(EditAnswer::Losses(player.edit_will_lack())),
        EditRequest::Save(to) => save(player, to, say),
        EditRequest::CancelSave => player.edit_cancel_save(),
        EditRequest::Close => player.edit_end()?,
        // The pointer over the picture, which the app looks after.
        EditRequest::PickGray(_) => {}
    }
    Ok(())
}

fn save(player: &Player, to: EditSave, say: &dyn Fn(EditAnswer)) {
    if let Err(e) = player.edit_save(to) {
        log::warn!("photo editor: the save did not start: {e}");
        say(EditAnswer::NotSaved(e));
    }
}
