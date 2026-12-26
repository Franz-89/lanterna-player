//! The photo editor for the Mac app: the panel of the core (`lanterna_core::panels::photo_edit`) with its requests,
//! its histogram and what the player answers, as one object.
//!
//! [`PhotoEditor`] is used on the main thread: Swift forwards the input, then paints what [`PhotoEditor::view`] says.
//! No call on the player that can wait is made there. What the panel asks of the player waits in order until the app
//! calls [`PhotoEditor::run_requests`] on the thread of its other commands; the answers wait until the app calls
//! [`PhotoEditor::take_news`] back on the main thread. [`PhotoEditorHost`] says when. The histogram is worked out on
//! a thread of its own.

mod view;

use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use lanterna_core as lc;
use lc::controls::Rect;
use lc::image::save::{Dropped, EditError, Saved};
use lc::input::Platform;
use lc::panels::photo_edit::{
    EditAnswer, EditFlow, EditKeyDown, EditPanel, EditRequest, EditTodo, HistogramThread, KEY_RUN,
    KeyUse, PICTURE_FOLLOW, PICTURE_FOLLOW_EVERY, PartId, TIP_PAD, begin_edit, error_id,
    picture_width, saved_text, tip_rect,
};
use lc::panels::settings::{NoteSetting, PanelTexts};
use lc::{EditStart, EditState};

use crate::bar::LayoutRect;
use crate::error::Res;
use crate::input::{KeyMods, ShortcutKey};
use crate::media::MediaProfile;
use crate::mirror::mirror_enum;
use crate::player::Player;
use crate::strings::by_id;
use crate::sync::lock_unpoisoned;

pub use view::*;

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
    Saved {
        path: String,
        /// The picture had transparency, which the file lacks.
        without_transparency: bool,
    },
    Failed {
        failure: Arc<EditFailure>,
    },
}

impl From<Result<Saved, EditError>> for EditSaveEnd {
    fn from(result: Result<Saved, EditError>) -> Self {
        match result {
            Ok(saved) => Self::Saved {
                path: saved.path.to_string_lossy().into_owned(),
                without_transparency: saved.dropped.contains(&Dropped::Transparency),
            },
            Err(error) => Self::Failed {
                failure: EditFailure::new(error),
            },
        }
    }
}

/// What a message says when the picture was saved at `path`; `without_transparency` as
/// [`EditSaveEnd::Saved`] says it.
#[uniffi::export]
pub fn edit_saved_text(path: String, without_transparency: bool) -> String {
    let dropped: &[Dropped] = if without_transparency {
        &[Dropped::Transparency]
    } else {
        &[]
    };
    saved_text(&by_id, Path::new(&path), dropped)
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
    lc::MediaProfile::from(profile).while_editing().into()
}

/// Width of the picture in a window `window_width` points wide while the editor is open.
#[uniffi::export]
pub fn edit_picture_width(window_width: f64) -> f64 {
    picture_width(window_width as f32, 1.0).into()
}

/// Where the tip with the name of `part` goes, `width` wide, in points of the panel.
#[uniffi::export]
pub fn edit_tip_rect(part: LayoutRect, width: f64) -> LayoutRect {
    tip_rect(Rect::from(part), width as f32).into()
}

/// The padding on the sides of the tip, in points.
#[uniffi::export]
pub fn edit_tip_pad() -> f64 {
    TIP_PAD.into()
}

/// How long after a change the place of the picture is read again, in seconds.
#[uniffi::export]
pub fn edit_picture_follow() -> f64 {
    PICTURE_FOLLOW.as_secs_f64()
}

/// How often the place of the picture is read while it is followed, in seconds.
#[uniffi::export]
pub fn edit_picture_follow_every() -> f64 {
    PICTURE_FOLLOW_EVERY.as_secs_f64()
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
        match begin_edit(&self.inner) {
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

/// What the threads of an editor share: the player, the app, and the answers that wait.
struct Link {
    player: Arc<lc::Player>,
    host: Arc<dyn PhotoEditorHost>,
    answers: Mutex<Vec<EditAnswer>>,
}

impl Link {
    fn say(&self, answer: EditAnswer) {
        let first = {
            let mut waiting = lock_unpoisoned(&self.answers);
            waiting.push(answer);
            waiting.len() == 1
        };
        if first {
            self.host.on_news();
        }
    }
}

/// The panel and the session beside it.
struct Editing {
    panel: EditPanel,
    flow: EditFlow,
}

impl Editing {
    fn new(panel: EditPanel) -> Self {
        Self {
            panel,
            flow: EditFlow::new(),
        }
    }

    fn input(&mut self, act: impl FnOnce(&mut EditPanel) -> Vec<EditRequest>) -> EditTodo {
        self.flow.input(&mut self.panel, act)
    }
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
    histogram: Mutex<HistogramThread>,
    /// The picture has to be followed, which the app has not heard yet.
    follow: AtomicBool,
}

impl PhotoEditor {
    fn with<R>(&self, act: impl FnOnce(&mut Editing) -> R) -> R {
        act(&mut lock_unpoisoned(&self.editing).0)
    }

    /// Gives the panel to `act`, then does what it asks for with the panel free again.
    fn act(&self, act: impl FnOnce(&mut Editing) -> EditTodo) {
        let todo = self.with(act);
        self.carry_out(todo);
    }

    fn carry_out(&self, todo: EditTodo) {
        if todo.requests {
            self.link.host.on_requests();
        }
        if todo.picture {
            self.follow.store(true, Ordering::Relaxed);
        }
        if todo.closed {
            self.with(|e| e.panel.set_picture(None, 1.0));
            // Its thread ends.
            *lock_unpoisoned(&self.histogram) = HistogramThread::default();
        } else if todo.histogram {
            let link = Arc::clone(&self.link);
            lock_unpoisoned(&self.histogram).ask(&self.link.player, move |answer| link.say(answer));
        }
    }

    /// Uses the part with this number, when it is there and enabled.
    fn use_part(
        &self,
        part: i32,
        act: impl FnOnce(&mut EditPanel, PartId) -> Vec<EditRequest>,
    ) -> bool {
        let todo = self.with(|e| {
            let id = e.flow.usable_part(&e.panel, part)?;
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
        let link = Link {
            player: Arc::clone(&begun.player),
            host,
            answers: Mutex::default(),
        };
        Arc::new(Self {
            editing: Mutex::new(Owned(Editing::new(panel))),
            link: Arc::new(link),
            histogram: Mutex::default(),
            follow: AtomicBool::new(false),
        })
    }

    /// All there is to paint and to describe now.
    pub fn view(&self) -> EditorView {
        self.with(|e| view::of(e))
    }

    // What the player says.

    /// Runs what waits, in its order. Not on the main thread.
    pub fn run_requests(&self) {
        let queue = self.with(|e| e.flow.queue());
        queue.run(&self.link.player, &|answer| self.link.say(answer));
    }

    /// Takes in what the player answered.
    pub fn take_news(&self) {
        let answers = std::mem::take(&mut *lock_unpoisoned(&self.link.answers));
        for answer in answers {
            self.act(|e| e.flow.hear(&mut e.panel, answer));
        }
    }

    /// The player read the picture (`PlayerListener::on_edit_ready`).
    pub fn picture_read(&self) {
        self.act(|e| e.flow.ask_state());
    }

    /// A save ended (`PlayerListener::on_edit_saved`), with `failure` when the picture was not saved.
    pub fn save_ended(&self, failure: Option<Arc<EditFailure>>) {
        self.act(|e| e.flow.save_ended(failure.map(|f| f.0.clone())));
    }

    // Opening and closing.

    /// Closes the editor, or asks first when changes would be lost.
    pub fn request_close(&self) {
        self.act(|e| e.input(EditPanel::request_close));
    }

    /// Closes the editor without a question. `tell` is false when the player ended the session itself.
    pub fn end(&self, tell: bool) {
        self.act(|e| e.flow.end(tell));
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
        self.act(|e| {
            e.flow
                .pointer_down(&mut e.panel, x as f32, y as f32, double_click)
        });
    }

    /// The pointer moved; `inside` when it is on the panel. Whether something of the panel changed.
    pub fn pointer_move(&self, x: f64, y: f64, inside: bool) -> bool {
        let (changed, todo) = self.with(|e| {
            e.flow
                .pointer_move(&mut e.panel, x as f32, y as f32, inside)
        });
        self.carry_out(todo);
        changed
    }

    /// The button that had gone down on the panel or on the picture went up.
    pub fn pointer_up(&self, x: f64, y: f64) {
        self.act(|e| e.flow.pointer_up(&mut e.panel, x as f32, y as f32));
    }

    /// The pointer was taken away while it held something.
    pub fn pointer_cancel(&self) {
        self.act(|e| e.flow.pointer_cancel(&mut e.panel));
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

    /// Whether the picture has to be followed since the last call ([`PhotoEditor::follow_picture`]).
    pub fn take_follow(&self) -> bool {
        self.follow.swap(false, Ordering::Relaxed)
    }

    /// Reads again where the picture lies, while the editor has something on it. `scale` is the one of the screen.
    pub fn follow_picture(&self, scale: f64) {
        let player = &self.link.player;
        self.with(|e| {
            e.flow
                .follow_picture(&mut e.panel, scale, || player.edit_picture_rect())
        });
    }

    /// The button went down on the picture. Whether the editor takes it.
    pub fn picture_down(&self, x: f64, y: f64) -> bool {
        let (taken, todo) = self.with(|e| e.flow.picture_down(&mut e.panel, x, y));
        self.carry_out(todo);
        taken
    }

    pub fn picture_move(&self, x: f64, y: f64) {
        self.act(|e| e.flow.picture_move(&mut e.panel, x, y));
    }

    /// The shape of the pointer over the picture, `None` for the usual one.
    pub fn picture_cursor(&self, x: f64, y: f64) -> Option<EditorCursor> {
        self.with(|e| e.panel.picture_cursor(x, y)).map(Into::into)
    }

    /// What to paint of the crop frame on a surface of `width` × `height` points on a screen of `scale`, with lines
    /// `thick` points thick. `None` when there is no frame.
    pub fn crop_shape(
        &self,
        width: f64,
        height: f64,
        scale: f64,
        thick: f64,
    ) -> Option<EditorCropShape> {
        let frame = self.with(|e| e.panel.crop_frame())?;
        let size = (width as f32, height as f32);
        Some(frame.shape(size, scale as f32, thick as f32).into())
    }

    // The keyboard.

    /// A key while the editor is open. False when it keeps its usual meaning. Both keys that delete are `Backspace`.
    pub fn key(&self, key: ShortcutKey, mods: KeyMods, repeating: bool) -> bool {
        let Some(key) = key.to_core() else {
            return false;
        };
        let down = EditKeyDown {
            key: Some(key),
            delete: false,
            mods: mods.into(),
            repeat: repeating,
        };
        let (used, todo) = self.with(|e| e.flow.key(&mut e.panel, Platform::MacOs, down));
        self.carry_out(todo);
        used != KeyUse::Unused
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
        self.with(|e| e.flow.focus_part(&mut e.panel, part))
    }
}

#[cfg(test)]
mod tests;
