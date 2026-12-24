//! Asking for a session, whose answer comes later from the thread of the player's commands.

use crate::engine::player::{EditStart, EditState, Player};
use crate::error::CoreError;
use crate::image::save::EditError;

/// Number of an editing session of this run: an answer for another one is dropped.
pub type SessionId = u64;

/// The session that was asked for and is not open yet.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EditOpening {
    last: SessionId,
    asked: Option<SessionId>,
}

impl EditOpening {
    /// The number of a new session, or `None` while another one is on its way.
    pub fn ask(&mut self) -> Option<SessionId> {
        if self.asked.is_some() {
            return None;
        }
        self.last += 1;
        self.asked = Some(self.last);
        self.asked
    }

    /// The answer for `session` came. Whether it is still wanted: when not, a session that began has to be ended.
    pub fn answered(&mut self, session: SessionId) -> bool {
        let wanted = self.asked == Some(session);
        if wanted {
            self.asked = None;
        }
        wanted
    }

    /// Forgets the session that was asked for.
    pub fn cancel(&mut self) {
        self.asked = None;
    }
}

/// Begins a session on the picture on screen. It can wait for the player and write the file: never on the main thread.
pub fn begin_edit(player: &Player) -> Result<(EditStart, EditState), EditError> {
    let start = player.edit_begin()?;
    // Without a state another file was opened in between.
    let state = player.edit_state();
    Ok((start, state.ok_or(EditError::Failed(CoreError::Cancelled))?))
}
