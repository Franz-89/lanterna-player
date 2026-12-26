//! The open editor beside its panel: which state is the latest, whether a save runs, what the pointer holds, which keys
//! are the editor's. It knows no toolkit and does nothing on the player by itself.
//!
//! - [`EditOpening`] numbers the sessions asked for, so that a late answer opens nothing.
//! - [`EditFlow`] gives every input to the [`EditPanel`], which the app keeps, and puts its requests in the
//!   [`EditQueue`]. What is left for the app comes back as an [`EditTodo`].
//! - The queue is emptied by [`EditQueue::run`] on the thread of the player's commands. The [`EditAnswer`]s go back to
//!   [`EditFlow::hear`] on the main thread.

mod histogram;
mod opening;
mod requests;

pub use histogram::HistogramThread;
pub use opening::{EditOpening, SessionId, begin_edit};
pub use requests::{EditAnswer, EditQueue};

use std::path::PathBuf;
use std::sync::Arc;

use super::{EditKey, EditPanel, EditRequest, KeyPress, Page, PartId};
use crate::engine::player::EditState;
use crate::image::save::EditError;
use crate::input::{Key, Mods, Platform};

/// What the app has to do after an input or an answer, besides painting the panel again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[must_use]
pub struct EditTodo {
    /// Requests wait: [`EditQueue::run`] has to be called on the thread of the player's commands.
    pub requests: bool,
    /// The histogram has to be worked out ([`HistogramThread::ask`]).
    pub histogram: bool,
    /// The place of the picture has to be read, now and until the player has followed
    /// ([`PICTURE_FOLLOW`](super::PICTURE_FOLLOW)).
    pub picture: bool,
    /// The editor is over: its panel goes, then what waited for it runs.
    pub closed: bool,
}

impl EditTodo {
    fn and(self, other: Self) -> Self {
        Self {
            requests: self.requests || other.requests,
            histogram: self.histogram || other.histogram,
            picture: self.picture || other.picture,
            closed: self.closed || other.closed,
        }
    }
}

/// What the pointer holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditHold {
    Panel,
    Picture,
}

/// Who used a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyUse {
    /// Nobody: it keeps its usual meaning.
    Unused,
    /// A shortcut of the whole editor.
    Editor,
    /// The part that has the keyboard.
    Panel,
}

/// A key as the keyboard gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditKeyDown {
    /// `None` for a key the shortcuts do not know.
    pub key: Option<Key>,
    /// It is the Delete key, which [`Key`] lacks.
    pub delete: bool,
    pub mods: Mods,
    /// It is held down.
    pub repeat: bool,
}

/// One session of the editor, from the panel that opens to the one that closes.
#[derive(Debug, Default)]
pub struct EditFlow {
    queue: Arc<EditQueue>,
    /// The number of the last requests sent: an older state is not shown.
    sent: u64,
    /// The end of a save, until the state after it arrives.
    save_end: Option<Option<EditError>>,
    /// A save was asked for and has not ended.
    saving: bool,
    /// The app's save dialog is open: the save has not started and will, or is given up.
    choosing: bool,
    wants_histogram: bool,
    needs_picture: bool,
    hold: Option<EditHold>,
    hovered: Option<PartId>,
    closed: bool,
}

impl EditFlow {
    pub fn new() -> Self {
        Self::default()
    }

    /// The requests that wait, for the thread that runs them.
    pub fn queue(&self) -> Arc<EditQueue> {
        Arc::clone(&self.queue)
    }

    /// The editor is over: nothing changes the panel any more.
    pub fn closed(&self) -> bool {
        self.closed
    }

    /// What the pointer holds. It stays after the end, for an app that has to let the pointer go.
    pub fn hold(&self) -> Option<EditHold> {
        self.hold
    }

    /// The part under the pointer.
    pub fn hovered(&self) -> Option<PartId> {
        self.hovered
    }

    /// The editor may still close by itself: the question is open, or a save runs after which it may. When not, what
    /// waited for it to close is forgotten.
    pub fn leaving(&self, panel: &EditPanel) -> bool {
        self.saving || panel.page() == Some(Page::Close)
    }

    /// Gives the panel to `act` and sends what it asks for.
    pub fn input(
        &mut self,
        panel: &mut EditPanel,
        act: impl FnOnce(&mut EditPanel) -> Vec<EditRequest>,
    ) -> EditTodo {
        if self.closed {
            return EditTodo::default();
        }
        let mut requests = act(panel);
        let close = requests.contains(&EditRequest::Close);
        // The end has its own way, and the pointer over the picture follows the panel by itself.
        requests.retain(|r| !matches!(r, EditRequest::Close | EditRequest::PickGray(_)));
        self.saving |= requests.iter().any(|r| matches!(r, EditRequest::Save(_)));
        let mut todo = EditTodo::default();
        if !requests.is_empty() {
            todo.requests = self.send(requests);
        }
        if close {
            return todo.and(self.end(true));
        }
        let wants = panel.wants_histogram();
        let had = std::mem::replace(&mut self.wants_histogram, wants);
        todo.histogram = wants && !had;
        let needs = panel.needs_picture();
        let needed = std::mem::replace(&mut self.needs_picture, needs);
        todo.picture = needs && !needed;
        if !needs {
            // Read again when it matters: with the crop tool the picture lies elsewhere.
            panel.set_picture(None, 1.0);
        }
        todo
    }

    /// Gives the panel the place of the picture, while the editor is open and has something on it
    /// ([`EditPanel::needs_picture`]); `place` reads it from the player (`Player::edit_picture_rect`, one short
    /// lock, so the main thread may call this) and is not called otherwise. `scale` is the one of the screen.
    /// Whether the panel was given a place; the app then paints the frame and the cursor again.
    pub fn follow_picture(
        &self,
        panel: &mut EditPanel,
        scale: f64,
        place: impl FnOnce() -> Option<[f64; 4]>,
    ) -> bool {
        if self.closed || !panel.needs_picture() {
            return false;
        }
        panel.set_picture(place(), scale);
        true
    }

    fn send(&mut self, requests: Vec<EditRequest>) -> bool {
        let (sent, schedule) = self.queue.push(requests);
        self.sent = sent;
        schedule
    }

    /// Asks the player how the session is.
    pub fn ask_state(&mut self) -> EditTodo {
        EditTodo {
            requests: !self.closed && self.send(Vec::new()),
            ..EditTodo::default()
        }
    }

    /// The editor is over. `tell` when the player does not know yet.
    pub fn end(&mut self, tell: bool) -> EditTodo {
        if self.closed {
            return EditTodo::default();
        }
        let requests = tell && self.send(vec![EditRequest::Close]);
        self.closed = true;
        EditTodo {
            requests,
            closed: true,
            ..EditTodo::default()
        }
    }

    /// A save ended, with `error` when the picture was not saved. The panel hears it with the state after it.
    pub fn save_ended(&mut self, error: Option<EditError>) -> EditTodo {
        if !self.closed {
            self.save_end = Some(error);
        }
        self.ask_state()
    }

    /// The user chose `target` for the copy that was asked about ([`EditAnswer::ChoosePlace`]).
    pub fn save_to(&mut self, target: PathBuf) -> EditTodo {
        let choosing = std::mem::take(&mut self.choosing);
        EditTodo {
            requests: choosing && !self.closed && self.send(vec![EditRequest::SaveTo(target)]),
            ..EditTodo::default()
        }
    }

    /// The user chose no file: nothing is saved, the edits stay, and what waited for the editor to
    /// close is forgotten.
    pub fn save_dropped(&mut self, panel: &mut EditPanel) -> EditTodo {
        if std::mem::take(&mut self.choosing) && !self.closed {
            self.saving = false;
            panel.save_dropped();
        }
        EditTodo::default()
    }

    /// Takes in what the player answered.
    pub fn hear(&mut self, panel: &mut EditPanel, answer: EditAnswer) -> EditTodo {
        if self.closed {
            return EditTodo::default();
        }
        match answer {
            EditAnswer::State(sent, state) => self.hear_state(panel, sent, state),
            EditAnswer::Losses(lost) => self.input(panel, |panel| {
                panel.ask_overwrite(lost);
                Vec::new()
            }),
            EditAnswer::NotSaved(error) => self.save_ended(Some(error)),
            EditAnswer::ChoosePlace(_) => {
                self.choosing = true;
                EditTodo::default()
            }
            EditAnswer::Histogram(histogram) => {
                panel.set_histogram(histogram);
                EditTodo::default()
            }
        }
    }

    fn hear_state(&mut self, panel: &mut EditPanel, sent: u64, mut state: EditState) -> EditTodo {
        // Nothing runs yet while the user chooses a file, but the panel is waiting for this save.
        state.saving |= self.choosing;
        let wants = self.wants_histogram;
        let mut todo = EditTodo::default();
        // The panel is ahead of an older state: the one after its last request is on its way.
        if self.sent == sent {
            let ended = self.save_end.take();
            if ended.is_some() {
                self.saving = false;
            }
            todo = self.input(panel, |panel| match ended {
                Some(error) => panel.save_finished(state, error.as_ref()),
                None => {
                    panel.set_state(state);
                    Vec::new()
                }
            });
        }
        if !self.closed {
            todo.histogram |= wants;
            // The crop tool, a turn or the end of a comparison moves the picture on screen.
            todo.picture |= self.needs_picture;
        }
        todo
    }

    /// The button went down on the panel, for the second time when `double_click`.
    pub fn pointer_down(
        &mut self,
        panel: &mut EditPanel,
        x: f32,
        y: f32,
        double_click: bool,
    ) -> EditTodo {
        self.hold = (!self.closed).then_some(EditHold::Panel);
        self.input(panel, |p| {
            p.focus_visible = false;
            if double_click {
                p.double_click(x, y)
            } else {
                p.pointer_down(x, y)
            }
        })
    }

    /// The pointer moved over the panel, or anywhere while it holds the panel; `inside` when it is on the panel.
    /// Whether something of the panel changed. While the picture is held this does nothing: see
    /// [`Self::picture_move`].
    pub fn pointer_move(
        &mut self,
        panel: &mut EditPanel,
        x: f32,
        y: f32,
        inside: bool,
    ) -> (bool, EditTodo) {
        match self.hold {
            _ if self.closed => return (false, EditTodo::default()),
            Some(EditHold::Panel) => {
                return (true, self.input(panel, |p| p.pointer_move(x, y)));
            }
            Some(EditHold::Picture) => return (false, EditTodo::default()),
            None => {}
        }
        let part = if inside {
            // Nothing is held, so it asks for nothing.
            panel.pointer_move(x, y);
            panel.hit(x, y)
        } else {
            panel.pointer_leave();
            None
        };
        // Most moves change nothing that is painted.
        let changed = std::mem::replace(&mut self.hovered, part) != part;
        (changed, EditTodo::default())
    }

    /// The button that had gone down on the panel or on the picture went up; `(x, y)` is on the panel.
    pub fn pointer_up(&mut self, panel: &mut EditPanel, x: f32, y: f32) -> EditTodo {
        match self.hold.take() {
            Some(EditHold::Panel) => self.input(panel, |p| p.pointer_up(x, y)),
            Some(EditHold::Picture) => self.input(panel, |p| p.picture_up().unwrap_or_default()),
            None => EditTodo::default(),
        }
    }

    /// The pointer was taken away while it held something.
    pub fn pointer_cancel(&mut self, panel: &mut EditPanel) -> EditTodo {
        match self.hold.take() {
            Some(_) => self.input(panel, EditPanel::pointer_cancel),
            None => EditTodo::default(),
        }
    }

    /// The button went down on the picture, in pixels of its surface. Whether the editor takes it.
    pub fn picture_down(&mut self, panel: &mut EditPanel, x: f64, y: f64) -> (bool, EditTodo) {
        let mut taken = false;
        let todo = self.input(panel, |p| {
            p.focus_visible = false;
            let requests = p.picture_down(x, y);
            taken = requests.is_some();
            requests.unwrap_or_default()
        });
        if taken && !self.closed {
            self.hold = Some(EditHold::Picture);
        }
        (taken, todo)
    }

    /// The pointer moved while it holds the picture.
    pub fn picture_move(&mut self, panel: &mut EditPanel, x: f64, y: f64) -> EditTodo {
        self.input(panel, |p| p.picture_move(x, y).unwrap_or_default())
    }

    /// A key while the editor is open. After one that is used the app calls [`EditPanel::settle`]
    /// [`KEY_RUN`](super::KEY_RUN) later, while [`EditPanel::settles`].
    pub fn key(
        &mut self,
        panel: &mut EditPanel,
        platform: Platform,
        down: EditKeyDown,
    ) -> (KeyUse, EditTodo) {
        if self.closed {
            return (KeyUse::Unused, EditTodo::default());
        }
        let EditKeyDown { mods, repeat, .. } = down;
        let mut todo = EditTodo::default();
        if let Some(key) = down.key {
            // A held Esc leaves one thing, not everything.
            if key == Key::Escape && repeat {
                return (KeyUse::Editor, todo);
            }
            let mut taken = false;
            todo = self.input(panel, |p| {
                let requests = p.editor_key(platform, key, mods);
                taken = requests.is_some();
                requests.unwrap_or_default()
            });
            if taken {
                return (KeyUse::Editor, todo);
            }
        }
        let on_frame = panel.focus() == PartId::CropFrame;
        let Some(key) = EditKey::of(platform, down).filter(|key| key.is_for_panel(mods, on_frame))
        else {
            return (KeyUse::Unused, todo);
        };
        let press = KeyPress {
            key,
            shift: mods.shift,
            alt: mods.alt,
            repeat,
        };
        (KeyUse::Panel, todo.and(self.input(panel, |p| p.key(press))))
    }

    /// The part with this number, when it is there and an assistive client may use it like the pointer.
    pub fn usable_part(&self, panel: &EditPanel, code: i32) -> Option<PartId> {
        let parts = panel.parts();
        let part = parts.iter().find(|p| p.id.code() == code && p.enabled)?;
        (!self.closed).then_some(part.id)
    }

    /// Moves the keyboard to the part with this number, or to the crop frame. Whether it is there.
    pub fn focus_part(&self, panel: &mut EditPanel, code: i32) -> bool {
        let id = if code == PartId::CropFrame.code() {
            panel.crop_frame().map(|_| PartId::CropFrame)
        } else {
            self.usable_part(panel, code)
        };
        if let Some(id) = id {
            panel.focus_part(id);
        }
        id.is_some()
    }
}

impl EditKey {
    /// The key of the panel for a key of the keyboard. On a Mac the key that deletes is Backspace.
    pub fn of(platform: Platform, down: EditKeyDown) -> Option<Self> {
        if down.delete {
            return Some(Self::Delete);
        }
        Some(match down.key? {
            Key::Left => Self::Left,
            Key::Right => Self::Right,
            Key::Up => Self::Up,
            Key::Down => Self::Down,
            Key::Tab => Self::Tab {
                backwards: down.mods.shift,
            },
            Key::PageUp => Self::PageUp,
            Key::PageDown => Self::PageDown,
            Key::Home => Self::Home,
            Key::End => Self::End,
            Key::Enter => Self::Enter,
            Key::Space => Self::Space,
            Key::Backspace if platform == Platform::MacOs => Self::Delete,
            _ => return None,
        })
    }

    pub const fn is_arrow(self) -> bool {
        matches!(self, Self::Left | Self::Right | Self::Up | Self::Down)
    }

    /// The panel takes the key with these modifiers. Alt resizes the crop frame (`on_frame`: the keyboard is on it)
    /// and is for nothing else.
    pub const fn is_for_panel(self, mods: Mods, on_frame: bool) -> bool {
        !mods.primary && !mods.control && (!mods.alt || (on_frame && self.is_arrow()))
    }
}

#[cfg(test)]
// Most steps of a test have nothing left for an app.
#[allow(unused_must_use)]
mod tests;
