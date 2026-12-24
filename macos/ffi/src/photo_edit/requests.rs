//! The requests of the panel on their way to the player: in their order, off the main thread, and only the last of the
//! changes that piled up. The answers wait beside them.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use lanterna_core as lc;
use lc::image::edit::Histogram;
use lc::image::save::{Dropped, EditError};
use lc::panels::photo_edit::EditRequest;
use lc::{EditSave, EditState, Result as CoreResult};

use super::PhotoEditorHost;
use crate::sync::lock_unpoisoned;

#[derive(Default)]
struct Pending {
    requests: VecDeque<EditRequest>,
    /// Number of the last call of [`Queue::push`].
    sent: u64,
    /// The app was asked to run what waits.
    scheduled: bool,
}

/// The requests that were not run yet.
#[derive(Default)]
pub(super) struct Queue(Mutex<Pending>);

impl Queue {
    /// Adds `requests` and gives their number, and whether the app has to be asked to run them.
    pub(super) fn push(&self, requests: Vec<EditRequest>) -> (u64, bool) {
        let mut pending = lock_unpoisoned(&self.0);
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
    pub(super) fn take(&self) -> (Vec<EditRequest>, u64) {
        let mut pending = lock_unpoisoned(&self.0);
        pending.scheduled = false;
        (std::mem::take(&mut pending.requests).into(), pending.sent)
    }
}

/// Something the player answered.
#[derive(Debug)]
pub(super) enum News {
    /// The state after the requests up to the number.
    State(u64, EditState),
    Losses(Result<Vec<Dropped>, EditError>),
    /// A save did not start.
    NotSaved(EditError),
    Histogram(Option<Arc<Histogram>>),
}

/// What the threads of an editor share: the player, the app, and what waits between them.
pub(super) struct Link {
    pub(super) player: Arc<lc::Player>,
    pub(super) host: Arc<dyn PhotoEditorHost>,
    queue: Arc<Queue>,
    news: Mutex<Vec<News>>,
}

impl Link {
    pub(super) fn new(
        player: Arc<lc::Player>,
        host: Arc<dyn PhotoEditorHost>,
        queue: Arc<Queue>,
    ) -> Self {
        Self {
            player,
            host,
            queue,
            news: Mutex::default(),
        }
    }

    pub(super) fn say(&self, news: News) {
        let first = {
            let mut waiting = lock_unpoisoned(&self.news);
            waiting.push(news);
            waiting.len() == 1
        };
        if first {
            self.host.on_news();
        }
    }

    pub(super) fn take_news(&self) -> Vec<News> {
        std::mem::take(&mut *lock_unpoisoned(&self.news))
    }

    /// Runs what waits, then says how the session is.
    pub(super) fn run_requests(&self) {
        let (requests, sent) = self.queue.take();
        for request in requests {
            if let Err(e) = self.run(request) {
                log::warn!("photo editor: {e}");
            }
        }
        if let Some(state) = self.player.edit_state() {
            self.say(News::State(sent, state));
        }
    }

    fn run(&self, request: EditRequest) -> CoreResult<()> {
        let player = &self.player;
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
            EditRequest::AskLosses => self.say(News::Losses(player.edit_will_lack())),
            EditRequest::Save(to) => self.save(to),
            EditRequest::CancelSave => player.edit_cancel_save(),
            EditRequest::Close => player.edit_end()?,
            // The pointer over the picture, which the app looks after.
            EditRequest::PickGray(_) => {}
        }
        Ok(())
    }

    fn save(&self, to: EditSave) {
        if let Err(e) = self.player.edit_save(to) {
            log::warn!("photo editor: the save did not start: {e}");
            self.say(News::NotSaved(e));
        }
    }
}
