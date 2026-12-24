//! The requests of the panel on their way to the player: in their order, off the main thread, and only the last of the
//! changes that piled up.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex};

use super::EditRequest;
use crate::common::util::lock;
use crate::engine::player::{EditSave, EditState, Player};
use crate::error::Result;
use crate::image::edit::Histogram;
use crate::image::save::{CopyProposal, Dropped, EditError};

/// Something the player answered, for [`EditFlow::hear`](super::EditFlow::hear).
#[derive(Debug, Clone)]
pub enum EditAnswer {
    /// The state after the requests up to the number.
    State(u64, EditState),
    Losses(std::result::Result<Vec<Dropped>, EditError>),
    /// A save did not start.
    NotSaved(EditError),
    Histogram(Option<Arc<Histogram>>),
    /// A copy cannot be written beside the picture: the app asks the user where, then
    /// [`EditFlow::save_to`](super::EditFlow::save_to) or
    /// [`EditFlow::save_dropped`](super::EditFlow::save_dropped). Only after
    /// [`EditQueue::run_asking_place`].
    ChoosePlace(CopyProposal),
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
        self.run_requests(player, say, None);
    }

    /// [`Self::run`] for an app with a save dialog: a copy that cannot be written beside the picture
    /// is asked about with [`EditAnswer::ChoosePlace`] instead of failing. `stays_beside` is the one
    /// of [`Player::edit_copy_proposal`].
    pub fn run_asking_place(
        &self,
        player: &Player,
        say: &dyn Fn(EditAnswer),
        stays_beside: &dyn Fn(&Path) -> bool,
    ) {
        self.run_requests(player, say, Some(stays_beside));
    }

    fn run_requests(
        &self,
        player: &Player,
        say: &dyn Fn(EditAnswer),
        ask_place: Option<&dyn Fn(&Path) -> bool>,
    ) {
        let (requests, sent) = self.take();
        for request in requests {
            if let Some(stays_beside) = ask_place
                && request == EditRequest::Save(EditSave::Copy)
                && let Some(proposal) = player.edit_copy_proposal(stays_beside)
            {
                say(EditAnswer::ChoosePlace(proposal));
                continue;
            }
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
        EditRequest::Save(to) => started(player.edit_save(to), say),
        EditRequest::SaveTo(target) => started(player.edit_save_to(&target), say),
        EditRequest::CancelSave => player.edit_cancel_save(),
        EditRequest::Close => player.edit_end()?,
        // The pointer over the picture, which the app looks after.
        EditRequest::PickGray(_) => {}
    }
    Ok(())
}

fn started(save: std::result::Result<(), EditError>, say: &dyn Fn(EditAnswer)) {
    if let Err(e) = save {
        log::warn!("photo editor: the save did not start: {e}");
        say(EditAnswer::NotSaved(e));
    }
}
