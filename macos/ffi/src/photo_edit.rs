//! The photo editor for the Mac app: the panel of the core (`lanterna_core::panels::photo_edit`) with its requests,
//! its histogram and what the player answers, as one object.
//!
//! [`PhotoEditor`] is used on the main thread: Swift forwards the input, then paints what [`PhotoEditor::view`] says.
//! No call on the player that can wait is made there. What the panel asks of the player waits in order until the app
//! calls [`PhotoEditor::run_requests`] on the thread of its other commands; the answers wait until the app calls
//! [`PhotoEditor::take_news`] back on the main thread. [`PhotoEditorHost`] says when. The histogram is worked out on
//! a thread of its own.

mod editing;
mod histogram;
mod pass;
mod requests;
mod view;

use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use lanterna_core as lc;
use lc::image::save::{EditError, Saved};
use lc::panels::photo_edit::{EditPanel, EditRequest, KEY_RUN, PartId, error_id, saved_text};
use lc::panels::settings::{NoteSetting, PanelTexts};
use lc::{CoreError, EditStart, EditState};

use crate::error::Res;
use crate::input::{KeyMods, ShortcutKey};
use crate::media::MediaProfile;
use crate::mirror::mirror_enum;
use crate::player::Player;
use crate::strings::by_id;
use crate::sync::lock_unpoisoned;

pub use pass::*;
pub use view::*;

use editing::{Editing, Todo};
use requests::Link;

/// Why the editor did not open, or a picture was not saved.
#[derive(Debug, uniffi::Object)]
pub struct EditFailure(EditError);

impl EditFailure {
    pub(crate) fn new(error: EditError) -> Arc<Self> {
        Arc::new(Self(error))
    }
}

#[uniffi::export]
impl EditFailure {
    /// The text to show, in the language of the interface.
    pub fn message(&self) -> String {
        by_id(error_id(&self.0)).to_owned()
    }

    /// The line for the log, in English.
    pub fn details(&self) -> String {
        self.0.to_string()
    }
}

/// How a save ended.
#[derive(Debug, Clone, uniffi::Enum)]
pub enum EditSaveEnd {
    Saved { path: String },
    Failed { failure: Arc<EditFailure> },
}

impl From<Result<Saved, EditError>> for EditSaveEnd {
    fn from(result: Result<Saved, EditError>) -> Self {
        match result {
            Ok(saved) => Self::Saved {
                path: saved.path.to_string_lossy().into_owned(),
            },
            Err(error) => Self::Failed {
                failure: EditFailure::new(error),
            },
        }
    }
}

/// What a message says when the picture was saved at `path`.
#[uniffi::export]
pub fn edit_saved_text(path: String) -> String {
    saved_text(&by_id, Path::new(&path))
}

/// Why a session ended by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum EditEnd {
    /// Another file was opened.
    OtherFile,
    /// The file changed on disk, or is gone.
    FileChanged,
}

mirror_enum!(lc::EditEnd, EditEnd; OtherFile, FileChanged);

/// What a message says when the file changed on disk while it was edited.
#[uniffi::export]
pub fn edit_file_changed_text() -> String {
    by_id(error_id(&EditError::Changed)).to_owned()
}

/// How long after the last key [`PhotoEditor::settle`] is called, in seconds.
#[uniffi::export]
pub fn edit_key_run() -> f64 {
    KEY_RUN.as_secs_f64()
}

/// What the viewer offers for a picture that is open in the editor: nothing that changes how the picture is shown,
/// other than zoom and pan.
#[uniffi::export]
pub fn profile_while_editing(profile: MediaProfile) -> MediaProfile {
    MediaProfile {
        rotate: false,
        slideshow: false,
        view360: false,
        fill_screen: false,
        aspect: false,
        cast: false,
        ..profile
    }
}

/// A session the player opened, from which [`PhotoEditor`] makes its panel.
#[derive(uniffi::Object)]
pub struct BegunEdit {
    player: Arc<lc::Player>,
    start: EditStart,
    state: EditState,
}

/// The answer to [`Player::begin_photo_edit`].
#[derive(Clone, uniffi::Enum)]
pub enum EditBegin {
    Begun { edit: Arc<BegunEdit> },
    Refused { failure: Arc<EditFailure> },
}

#[uniffi::export]
impl Player {
    /// Opens the photo editor on the picture on screen. It can wait for the player and write the file: never on the
    /// main thread.
    pub fn begin_photo_edit(&self) -> EditBegin {
        let begun = self.inner.edit_begin().and_then(|start| {
            // Without a state another file was opened in between.
            let state = self.inner.edit_state();
            let state = state.ok_or(EditError::Failed(CoreError::Cancelled))?;
            Ok((start, state))
        });
        match begun {
            Ok((start, state)) => EditBegin::Begun {
                edit: Arc::new(BegunEdit {
                    player: Arc::clone(&self.inner),
                    start,
                    state,
                }),
            },
            Err(error) => EditBegin::Refused {
                failure: EditFailure::new(error),
            },
        }
    }

    /// Closes a session that was begun and is not wanted any more.
    pub fn end_photo_edit(&self) -> Res<()> {
        Ok(self.inner.edit_end()?)
    }
}

/// What the app gives to the editor. Implemented in Swift. None of these may call the editor back before it returns.
#[uniffi::export(with_foreign)]
pub trait PhotoEditorHost: Send + Sync {
    /// The height of `text` in the small font of the panels, wrapped to `width`, in points. Called inside a call of
    /// the editor.
    fn note_height(&self, text: String, width: f64) -> f64;
    /// Requests wait: call `PhotoEditor::run_requests` where the other commands of the player run.
    fn on_requests(&self);
    /// Answers wait: call `PhotoEditor::take_news` on the main thread. Called from any thread.
    fn on_news(&self);
}

/// The panel holds the two `Rc`s that measure its texts.
struct Owned(Editing);

// SAFETY: the `Rc`s are made in `PhotoEditor::new` for this panel alone, no clone of them leaves it, and what they
// capture is `Send`. The panel is only used under the mutex of `PhotoEditor`, so they move between threads as a whole
// with their only owner.
unsafe impl Send for Owned {}

/// The open photo editor.
#[derive(uniffi::Object)]
pub struct PhotoEditor {
    editing: Mutex<Owned>,
    link: Arc<Link>,
    /// Made when the histogram is first on screen.
    histogram: Mutex<Option<histogram::Worker>>,
}

impl PhotoEditor {
    fn with<R>(&self, act: impl FnOnce(&mut Editing) -> R) -> R {
        act(&mut lock_unpoisoned(&self.editing).0)
    }

    /// Gives the panel to `act`, then does what it asks for with the panel free again.
    fn act(&self, act: impl FnOnce(&mut Editing) -> Todo) {
        let todo = self.with(act);
        self.carry_out(todo);
    }

    fn carry_out(&self, todo: Todo) {
        if todo.requests {
            self.link.host.on_requests();
        }
        let mut histogram = lock_unpoisoned(&self.histogram);
        if self.with(|e| e.closed) {
            // Its thread ends.
            *histogram = None;
        } else if todo.histogram {
            if histogram.is_none() {
                match histogram::Worker::start(Arc::clone(&self.link)) {
                    Ok(worker) => *histogram = Some(worker),
                    Err(e) => log::warn!("cannot start the histogram thread: {e}"),
                }
            }
            if let Some(worker) = &*histogram {
                worker.ask();
            }
        }
    }

    /// Uses the part with this number, when it is there and enabled.
    fn use_part(
        &self,
        part: i32,
        act: impl FnOnce(&mut EditPanel, PartId) -> Vec<EditRequest>,
    ) -> bool {
        let todo = self.with(|e| {
            let id = e.usable_part(part)?;
            Some(e.input(|p| act(p, id)))
        });
        let there = todo.is_some();
        self.carry_out(todo.unwrap_or_default());
        there
    }
}

#[uniffi::export]
impl PhotoEditor {
    /// The panel of the session `begun`, `height` points tall.
    #[uniffi::constructor]
    pub fn new(begun: Arc<BegunEdit>, host: Arc<dyn PhotoEditorHost>, height: f64) -> Arc<Self> {
        let measure = Arc::clone(&host);
        let texts = PanelTexts {
            text: by_id,
            note_height: Rc::new(move |text: &str, width: f32| {
                measure.note_height(text.to_owned(), width.into()) as f32
            }),
            // The font of the Mac app has one size, and the text itself tells the languages apart.
            setting: Rc::new(|| NoteSetting {
                language: "",
                scale: 1.0,
            }),
        };
        let panel = EditPanel::new(&begun.start, begun.state.clone(), height as f32, texts);
        let editing = Editing::new(panel);
        let link = Link::new(Arc::clone(&begun.player), host, editing.queue());
        Arc::new(Self {
            editing: Mutex::new(Owned(editing)),
            link: Arc::new(link),
            histogram: Mutex::new(None),
        })
    }

    /// All there is to paint and to describe now.
    pub fn view(&self) -> EditorView {
        self.with(|e| view::of(e))
    }

    // What the player says.

    /// Runs what waits, in its order. Not on the main thread.
    pub fn run_requests(&self) {
        self.link.run_requests();
    }

    /// Takes in what the player answered.
    pub fn take_news(&self) {
        for news in self.link.take_news() {
            self.act(|e| e.hear(news));
        }
    }

    /// The player read the picture (`PlayerListener::on_edit_ready`).
    pub fn picture_read(&self) {
        self.act(Editing::ask_state);
    }

    /// A save ended (`PlayerListener::on_edit_saved`), with `failure` when the picture was not saved.
    pub fn save_ended(&self, failure: Option<Arc<EditFailure>>) {
        self.act(|e| e.save_ended(failure.map(|f| f.0.clone())));
    }

    // Opening and closing.

    /// Closes the editor, or asks first when changes would be lost.
    pub fn request_close(&self) {
        self.act(|e| e.input(EditPanel::request_close));
    }

    /// Closes the editor without a question. `tell` is false when the player ended the session itself.
    pub fn end(&self, tell: bool) {
        self.act(|e| e.end(tell));
    }

    pub fn set_height(&self, height: f64) {
        self.with(|e| e.panel.set_height(height as f32));
    }

    /// The language of the interface changed.
    pub fn texts_changed(&self) {
        self.with(|e| e.panel.texts_changed());
    }

    // The pointer over the panel, in points from its top left corner.

    /// The button went down on the panel, for the second time when `double_click`.
    pub fn pointer_down(&self, x: f64, y: f64, double_click: bool) {
        self.act(|e| e.pointer_down(x as f32, y as f32, double_click));
    }

    /// The pointer moved; `inside` when it is on the panel. Whether something of the panel changed.
    pub fn pointer_move(&self, x: f64, y: f64, inside: bool) -> bool {
        let (changed, todo) = self.with(|e| e.pointer_move(x as f32, y as f32, inside));
        self.carry_out(todo);
        changed
    }

    /// The button that had gone down on the panel or on the picture went up.
    pub fn pointer_up(&self, x: f64, y: f64) {
        self.act(|e| e.pointer_up(x as f32, y as f32));
    }

    /// The pointer was taken away while it held something.
    pub fn pointer_cancel(&self) {
        self.act(Editing::pointer_cancel);
    }

    /// Scrolls the panel down by `delta` points.
    pub fn wheel(&self, delta: f64) {
        self.act(|e| {
            e.input(|p| {
                p.wheel(delta as f32);
                Vec::new()
            })
        });
    }

    // The pointer over the picture, in pixels from its top left corner.

    /// Reads again where the picture lies, while the editor has something on it. `scale` is the one of the screen.
    pub fn follow_picture(&self, scale: f64) {
        if self.with(|e| e.needs_picture()) {
            let place = self.link.player.edit_picture_rect();
            self.with(|e| e.panel.set_picture(place, scale));
        }
    }

    /// The button went down on the picture. Whether the editor takes it.
    pub fn picture_down(&self, x: f64, y: f64) -> bool {
        let (taken, todo) = self.with(|e| e.picture_down(x, y));
        self.carry_out(todo);
        taken
    }

    pub fn picture_move(&self, x: f64, y: f64) {
        self.act(|e| e.input(|p| p.picture_move(x, y).unwrap_or_default()));
    }

    /// The shape of the pointer over the picture, `None` for the usual one.
    pub fn picture_cursor(&self, x: f64, y: f64) -> Option<EditorCursor> {
        self.with(|e| e.panel.picture_cursor(x, y)).map(Into::into)
    }

    // The keyboard.

    /// A key while the editor is open. False when it keeps its usual meaning. Both keys that delete are `Backspace`.
    pub fn key(&self, key: ShortcutKey, mods: KeyMods, repeating: bool) -> bool {
        let Some(key) = key.to_core() else {
            return false;
        };
        let (taken, todo) = self.with(|e| e.key(key, mods.into(), repeating));
        self.carry_out(todo);
        taken
    }

    /// Ends a run of key presses on one part, which is one step to undo ([`EditorView::settles`]).
    pub fn settle(&self) {
        self.act(|e| e.input(EditPanel::settle));
    }

    // Assistive technology.

    /// Presses the part with this number. Whether it is there to be used.
    pub fn press(&self, part: i32) -> bool {
        self.use_part(part, |p, id| p.press(id))
    }

    /// Sets a slider to a value of its range. Whether it is there to be used.
    pub fn set_value(&self, part: i32, value: f64) -> bool {
        self.use_part(part, |p, id| p.set_value(id, value))
    }

    /// Moves the keyboard to a part, or to the crop frame. Whether it is there.
    pub fn focus_part(&self, part: i32) -> bool {
        self.with(|e| e.focus_part(part))
    }
}

#[cfg(test)]
mod tests;
