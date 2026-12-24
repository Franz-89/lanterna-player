//! The panel with what surrounds it while the editor is open, without the player: which state is the latest, whether a
//! save runs, what the pointer holds.

use std::sync::Arc;

use lanterna_core as lc;
use lc::image::save::EditError;
use lc::input::{Key, Mods, Platform};
use lc::panels::photo_edit::{EditKey, EditPanel, EditRequest, KeyPress, Page, PartId, Tab};

use super::requests::{News, Queue};

/// What has to happen after an input, once the panel is free again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Todo {
    /// The app has to run the requests that wait.
    pub(super) requests: bool,
    /// The histogram has to be worked out.
    pub(super) histogram: bool,
}

/// What the pointer holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Hold {
    Panel,
    Picture,
}

pub(super) struct Editing {
    pub(super) panel: EditPanel,
    queue: Arc<Queue>,
    /// The number of the last requests sent: an older state is not shown.
    sent: u64,
    /// The end of a save, until the state after it arrives.
    save_end: Option<Option<EditError>>,
    /// A save was asked for and has not ended.
    saving: bool,
    wants_histogram: bool,
    pub(super) hold: Option<Hold>,
    hovered: Option<PartId>,
    /// The editor is over: nothing changes the panel any more.
    pub(super) closed: bool,
}

impl Editing {
    pub(super) fn new(panel: EditPanel) -> Self {
        Self {
            panel,
            queue: Arc::default(),
            sent: 0,
            save_end: None,
            saving: false,
            wants_histogram: false,
            hold: None,
            hovered: None,
            closed: false,
        }
    }

    pub(super) fn queue(&self) -> Arc<Queue> {
        Arc::clone(&self.queue)
    }

    /// Something of the editor is on the picture: the crop frame, or the next click picks the gray point.
    pub(super) fn needs_picture(&self) -> bool {
        !self.closed && (self.panel.tab() == Tab::Crop || self.panel.picking_gray())
    }

    /// The editor may still close by itself: the question is open, or a save runs after which it may.
    pub(super) fn leaving(&self) -> bool {
        self.saving || self.panel.page() == Some(Page::Close)
    }

    /// Gives the panel to `act` and sends what it asks for.
    pub(super) fn input(&mut self, act: impl FnOnce(&mut EditPanel) -> Vec<EditRequest>) -> Todo {
        if self.closed {
            return Todo::default();
        }
        let mut requests = act(&mut self.panel);
        let close = requests.contains(&EditRequest::Close);
        requests.retain(|r| !matches!(r, EditRequest::Close | EditRequest::PickGray(_)));
        self.saving |= requests.iter().any(|r| matches!(r, EditRequest::Save(_)));
        let mut todo = Todo::default();
        if !requests.is_empty() {
            todo.requests = self.send(requests);
        }
        if close {
            todo.requests |= self.end(true).requests;
            return todo;
        }
        let wants = self.panel.wants_histogram();
        let had = std::mem::replace(&mut self.wants_histogram, wants);
        todo.histogram = wants && !had;
        if !self.needs_picture() {
            // Read again when it matters: with the crop tool the picture lies elsewhere.
            self.panel.set_picture(None, 1.0);
        }
        todo
    }

    fn send(&mut self, requests: Vec<EditRequest>) -> bool {
        let (sent, schedule) = self.queue.push(requests);
        self.sent = sent;
        schedule
    }

    /// Asks the player how the session is.
    pub(super) fn ask_state(&mut self) -> Todo {
        Todo {
            requests: !self.closed && self.send(Vec::new()),
            histogram: false,
        }
    }

    /// The editor is over. `tell` when the player does not know yet.
    pub(super) fn end(&mut self, tell: bool) -> Todo {
        if self.closed {
            return Todo::default();
        }
        let requests = tell && self.send(vec![EditRequest::Close]);
        self.closed = true;
        self.hold = None;
        self.panel.set_picture(None, 1.0);
        Todo {
            requests,
            histogram: false,
        }
    }

    pub(super) fn save_ended(&mut self, error: Option<EditError>) -> Todo {
        if !self.closed {
            self.save_end = Some(error);
        }
        self.ask_state()
    }

    pub(super) fn hear(&mut self, news: News) -> Todo {
        if self.closed {
            return Todo::default();
        }
        match news {
            News::State(sent, state) => {
                let wants = self.wants_histogram;
                let mut todo = Todo::default();
                // The panel is ahead of an older state: the one after its last request is on its way.
                if self.sent == sent {
                    let ended = self.save_end.take();
                    if ended.is_some() {
                        self.saving = false;
                    }
                    todo = self.input(|panel| match ended {
                        Some(error) => panel.save_finished(state, error.as_ref()),
                        None => {
                            panel.set_state(state);
                            Vec::new()
                        }
                    });
                }
                todo.histogram |= wants && !self.closed;
                todo
            }
            News::Losses(lost) => self.input(|panel| {
                panel.ask_overwrite(lost);
                Vec::new()
            }),
            News::NotSaved(error) => self.save_ended(Some(error)),
            News::Histogram(histogram) => {
                self.panel.set_histogram(histogram);
                Todo::default()
            }
        }
    }

    pub(super) fn pointer_down(&mut self, x: f32, y: f32, double_click: bool) -> Todo {
        self.hold = (!self.closed).then_some(Hold::Panel);
        self.input(|p| {
            p.focus_visible = false;
            if double_click {
                p.double_click(x, y)
            } else {
                p.pointer_down(x, y)
            }
        })
    }

    pub(super) fn pointer_move(&mut self, x: f32, y: f32, inside: bool) -> (bool, Todo) {
        match self.hold {
            Some(Hold::Panel) => return (true, self.input(|p| p.pointer_move(x, y))),
            Some(Hold::Picture) => return (false, Todo::default()),
            None => {}
        }
        let part = if inside && !self.closed {
            // Nothing is held, so it asks for nothing.
            self.panel.pointer_move(x, y);
            self.panel.hit(x, y)
        } else {
            self.panel.pointer_leave();
            None
        };
        // Most moves change nothing that is painted.
        let changed = std::mem::replace(&mut self.hovered, part) != part;
        (changed, Todo::default())
    }

    pub(super) fn pointer_up(&mut self, x: f32, y: f32) -> Todo {
        match self.hold.take() {
            Some(Hold::Panel) => self.input(|p| p.pointer_up(x, y)),
            Some(Hold::Picture) => self.input(|p| p.picture_up().unwrap_or_default()),
            None => Todo::default(),
        }
    }

    pub(super) fn pointer_cancel(&mut self) -> Todo {
        match self.hold.take() {
            Some(_) => self.input(EditPanel::pointer_cancel),
            None => Todo::default(),
        }
    }

    pub(super) fn picture_down(&mut self, x: f64, y: f64) -> (bool, Todo) {
        let mut taken = false;
        let todo = self.input(|p| {
            p.focus_visible = false;
            let requests = p.picture_down(x, y);
            taken = requests.is_some();
            requests.unwrap_or_default()
        });
        if taken && !self.closed {
            self.hold = Some(Hold::Picture);
        }
        (taken, todo)
    }

    pub(super) fn key(&mut self, key: Key, mods: Mods, repeat: bool) -> (bool, Todo) {
        if self.closed {
            return (false, Todo::default());
        }
        // A held Esc leaves one thing, not everything.
        if key == Key::Escape && repeat {
            return (true, Todo::default());
        }
        let mut taken = false;
        let todo = self.input(|p| {
            let requests = p.editor_key(Platform::MacOs, key, mods);
            taken = requests.is_some();
            requests.unwrap_or_default()
        });
        if taken {
            return (true, todo);
        }
        let on_frame = self.panel.focus() == PartId::CropFrame;
        match edit_key_of(key, mods.shift).filter(|key| takes_key(*key, mods, on_frame)) {
            Some(key) => {
                let press = KeyPress {
                    key,
                    shift: mods.shift,
                    alt: mods.alt,
                    repeat,
                };
                (true, self.input(|p| p.key(press)))
            }
            None => (false, todo),
        }
    }

    /// The part with this number, when it is there and an assistive client may use it like the pointer.
    pub(super) fn usable_part(&self, code: i32) -> Option<PartId> {
        let parts = self.panel.parts();
        let part = parts.iter().find(|p| p.id.code() == code && p.enabled)?;
        (!self.closed).then_some(part.id)
    }

    pub(super) fn focus_part(&mut self, code: i32) -> bool {
        let id = if code == PartId::CropFrame.code() {
            self.panel.crop_frame().map(|_| PartId::CropFrame)
        } else {
            self.usable_part(code)
        };
        if let Some(id) = id {
            self.panel.focus_part(id);
        }
        id.is_some()
    }
}

/// The key of the panel for a key of the keyboard.
pub(super) fn edit_key_of(key: Key, shift: bool) -> Option<EditKey> {
    Some(match key {
        Key::Left => EditKey::Left,
        Key::Right => EditKey::Right,
        Key::Up => EditKey::Up,
        Key::Down => EditKey::Down,
        Key::Tab => EditKey::Tab { backwards: shift },
        Key::PageUp => EditKey::PageUp,
        Key::PageDown => EditKey::PageDown,
        Key::Home => EditKey::Home,
        Key::End => EditKey::End,
        Key::Enter => EditKey::Enter,
        Key::Space => EditKey::Space,
        Key::Backspace => EditKey::Delete,
        _ => return None,
    })
}

/// The panel takes `key` with these modifiers. Option resizes the crop frame and is for nothing else.
pub(super) fn takes_key(key: EditKey, mods: Mods, on_frame: bool) -> bool {
    let arrow = matches!(
        key,
        EditKey::Left | EditKey::Right | EditKey::Up | EditKey::Down
    );
    !mods.primary && !mods.control && (!mods.alt || (on_frame && arrow))
}
