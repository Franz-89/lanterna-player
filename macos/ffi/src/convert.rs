//! File conversion for the Mac app: the core's session (`lanterna_core::convert::Session`) and its model of the panel
//! (`lanterna_core::panels::convert`) behind one object. Swift paints the [`ConvertScene`] it is given, hands over the
//! pointer, the keys and what its pickers chose, and does what only the app can ([`ConvertAction`]).
//!
//! Every call is made on the main thread. The threads of the session only call [`ConvertHost::changed`], after which the
//! app calls [`Converter::poll`].

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use lanterna_core as lc;
use lc::controls::Rect;
use lc::convert::{Destination, Notice, Session, Tools};
use lc::engine::mpv::MpvLib;
use lc::panels::convert::{
    BlockId, BlockKind, ConvertPanel, Item, Outcome, Part, cut_path, finished_notice, frame_wait,
    newly_said,
};
use lc::panels::settings::{NoteSetting, PanelTexts};
use lc::panels::{PanelKey, Scroll, viewport_height};
use lc::theme::{SETTINGS_HEADER_H, SETTINGS_W};

use crate::player::Player;
use crate::strings::by_id;
use crate::sync::lock_unpoisoned;
use crate::*;

#[cfg(test)]
mod tests;

/// What the app gives to the converter. Implemented in Swift.
#[uniffi::export(with_foreign)]
pub trait ConvertHost: Send + Sync {
    /// The height of `text` in the small font of the panels, wrapped to `width`, in points. Called inside a call of
    /// the converter, which it must not call back.
    fn note_height(&self, text: String, width: f64) -> f64;
    /// The session has something for [`Converter::poll`]. Called from any thread; it must only post to the main thread.
    fn changed(&self);
}

/// What the app has to do after the user used the panel.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ConvertAction {
    Close,
    AddFiles,
    AddFolder,
    /// Pick the folder for the new files; `start` is the one chosen before.
    ChooseFolder {
        start: Option<String>,
    },
    /// Show this new file, selected in its folder.
    ShowFolder {
        path: String,
    },
}

/// What became of a key, or of a press by assistive technology.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ConvertInput {
    /// False when the key keeps its usual meaning.
    pub taken: bool,
    pub action: Option<ConvertAction>,
}

/// The keys the panel answers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ConvertKey {
    Left,
    Right,
    Up,
    Down,
    Tab,
    BackTab,
    /// Return and Space.
    Activate,
    PageUp,
    PageDown,
    Home,
    End,
    Escape,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ConvertPartKind {
    Close,
    Button,
    /// One of several, of which [`ConvertScenePart::selected`] is taken.
    Choice,
    /// A file that was not converted: an item of a list, which only takes the focus.
    Failure,
}

/// Something of the panel that takes the pointer or the keyboard, in Tab order.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ConvertScenePart {
    /// The same for as long as the part is there.
    pub id: String,
    pub kind: ConvertPartKind,
    /// In points of the panel, scrolled.
    pub rect: LayoutRect,
    pub text: String,
    /// Why a failed file was not converted, written under its name; else empty.
    pub detail: String,
    /// What a screen reader says.
    pub name: String,
    pub selected: bool,
    pub enabled: bool,
    /// The button the panel is waiting for.
    pub primary: bool,
    pub hovered: bool,
    pub pressed: bool,
    /// The keyboard is on it and shows its ring.
    pub focused: bool,
    /// A quality that stands inside the one frame of its row ([`ConvertScene::frames`]).
    pub joined: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, uniffi::Enum)]
pub enum ConvertBlockKind {
    Heading,
    Line,
    /// A folder, cut in its middle ([`ConvertSceneBlock::shown`]).
    Path,
    Note,
    Warning,
    /// The bar of the whole batch, filled this far from 0 to 1.
    Progress {
        share: f64,
    },
}

/// Something of the panel that is only shown.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ConvertSceneBlock {
    pub id: String,
    pub kind: ConvertBlockKind,
    pub rect: LayoutRect,
    /// The whole text; the name of a progress bar.
    pub text: String,
    /// What is painted.
    pub shown: String,
}

/// The line of the longest side of a custom size, by the id of its block.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ConvertSide {
    pub id: String,
    pub text: String,
}

/// What to read aloud after the panel changed from the lines `before` to the lines `after`.
#[uniffi::export]
pub fn convert_newly_said(before: Vec<ConvertSide>, after: Vec<ConvertSide>) -> Vec<String> {
    let lines = |sides: Vec<ConvertSide>| {
        sides
            .into_iter()
            .map(|side| (side.id, side.text))
            .collect::<Vec<_>>()
    };
    newly_said(&lines(before), &lines(after))
}

/// All there is to paint and to describe.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ConvertScene {
    pub title: String,
    /// The name of the list of failed files.
    pub failures_name: String,
    /// Where what scrolls is seen; the close button and the title stand above it.
    pub viewport: LayoutRect,
    pub scroll: f64,
    pub max_scroll: f64,
    pub parts: Vec<ConvertScenePart>,
    pub blocks: Vec<ConvertSceneBlock>,
    /// The ids of the parts and the blocks as a screen reader walks them.
    pub order: Vec<String>,
    /// The frames around the qualities that stand side by side.
    pub frames: Vec<LayoutRect>,
    /// The part the keyboard is on, while it shows its ring.
    pub focus: Option<String>,
    /// What [`convert_newly_said`] compares.
    pub custom_sides: Vec<ConvertSide>,
}

/// What to say when a batch ended, or did not start.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ConvertNotice {
    pub text: String,
    /// Something went wrong.
    pub problem: bool,
    /// The destination was refused: the open panel shows it itself.
    pub cannot_write: bool,
}

fn part_id(part: Part) -> String {
    format!("part {part:?}")
}

/// The panel holds the two `Rc`s that measure its texts.
struct Owned(ConvertPanel);

// SAFETY: the `Rc`s are made in `Converter::texts` for this panel alone, no clone of them leaves it, and what they
// capture is `Send`. The panel is only used under the mutex of `Converter`, so they move between threads as a whole with
// their only owner.
unsafe impl Send for Owned {}

struct State {
    /// `None` once the app shuts it down.
    session: Option<Session>,
    /// There while the panel is open.
    panel: Option<Owned>,
    /// Where the pointer is on the panel.
    pointer: Option<(f32, f32)>,
    /// When the session was last taken in.
    drawn: Option<Instant>,
    /// The player with a file open, while the panel is shown.
    player: Option<Arc<lc::Player>>,
}

impl State {
    fn panel(&mut self) -> Option<&mut ConvertPanel> {
        self.panel.as_mut().map(|p| &mut p.0)
    }

    /// Hands the session as it is now to the panel.
    fn sync(&mut self) {
        let (Some(session), Some(panel)) = (&self.session, &mut self.panel) else {
            return;
        };
        panel.0.update(session.view());
        self.hover();
    }

    /// The part under the pointer lights up: it may be another one without the pointer moving.
    fn hover(&mut self) -> bool {
        let pointer = self.pointer;
        let Some(panel) = self.panel() else {
            return false;
        };
        let hot = pointer.and_then(|(x, y)| panel.hit(x, y));
        std::mem::replace(&mut panel.hot, hot) != hot
    }

    /// Tells the session which sound track of the open file is heard: the one that is converted.
    fn hear(&mut self) {
        let heard = self.player.as_ref().and_then(|p| p.heard_audio());
        if let Some(session) = self.session.as_mut() {
            session.set_open_file(heard);
        }
    }

    /// Does what the core can do of `outcome`; the rest is for the app.
    fn apply(&mut self, outcome: Outcome) -> Option<ConvertAction> {
        // The person may have changed the track since the file was listed.
        if matches!(outcome, Outcome::Convert) {
            self.hear();
        }
        let session = self.session.as_mut()?;
        match outcome {
            Outcome::None => {}
            Outcome::Close => return Some(ConvertAction::Close),
            Outcome::AddFiles => return Some(ConvertAction::AddFiles),
            Outcome::AddFolder => return Some(ConvertAction::AddFolder),
            Outcome::ChooseFolder => {
                let start = session.saved().folder.as_deref().map(path_string);
                return Some(ConvertAction::ChooseFolder { start });
            }
            Outcome::ShowFolder(file) => {
                return Some(ConvertAction::ShowFolder {
                    path: path_string(&file),
                });
            }
            outcome @ (Outcome::Choose(..) | Outcome::Quality(..) | Outcome::Size(..)) => {
                // Swift saves the choices after every call, see `Converter::keep`.
                session.take(&outcome);
            }
            Outcome::Beside => session.set_destination(Destination::Beside),
            Outcome::Convert => {
                session.start();
            }
            Outcome::Cancel => session.cancel(),
            Outcome::Again => session.clear(),
        }
        self.sync();
        None
    }
}

#[derive(uniffi::Object)]
pub struct Converter {
    state: Mutex<State>,
    host: Arc<dyn ConvertHost>,
}

impl Converter {
    fn with<R>(&self, act: impl FnOnce(&mut State) -> R) -> R {
        act(&mut lock_unpoisoned(&self.state))
    }

    /// Changes the session and shows what became of it.
    fn change(&self, act: impl FnOnce(&mut Session)) {
        self.with(|s| {
            if let Some(session) = s.session.as_mut() {
                act(session);
            }
            s.sync();
        });
    }

    fn texts(&self) -> PanelTexts {
        let host = Arc::clone(&self.host);
        PanelTexts {
            text: by_id,
            note_height: Rc::new(move |text: &str, width: f32| {
                host.note_height(text.to_owned(), width.into()) as f32
            }),
            // The font of the Mac app has one size, and a language change makes the panel again.
            setting: Rc::new(|| NoteSetting {
                language: "",
                scale: 1.0,
            }),
        }
    }

    /// `path` cut in its middle to fit one line `width` wide.
    fn cut(&self, path: &str, width: f32) -> String {
        let line = self.host.note_height("x".to_owned(), width.into());
        cut_path(path, |s| {
            self.host.note_height(s.to_owned(), width.into()) <= line
        })
    }

    fn scene_of(&self, c: &ConvertPanel) -> ConvertScene {
        let parts = c.parts();
        let blocks = c.blocks();
        let named = |id: BlockId| format!("block {id:?}");
        let block_id = |i: usize| named(blocks[i].id);
        let order = c
            .reading_order()
            .into_iter()
            .map(|item| match item {
                Item::Part(i) => part_id(parts[i].part),
                Item::Block(i) => block_id(i),
            })
            .collect();
        let focus = c.focus_visible.then_some(c.focus);
        ConvertScene {
            title: c.title().to_owned(),
            failures_name: c.failures_name().to_owned(),
            viewport: Rect::new(
                0.0,
                SETTINGS_HEADER_H,
                SETTINGS_W,
                viewport_height(c.height),
            )
            .into(),
            scroll: c.scroll.into(),
            max_scroll: c.max_scroll().into(),
            parts: parts
                .iter()
                .map(|p| ConvertScenePart {
                    id: part_id(p.part),
                    kind: match p.part {
                        Part::Close => ConvertPartKind::Close,
                        Part::Failure(_) => ConvertPartKind::Failure,
                        _ if p.selected.is_some() => ConvertPartKind::Choice,
                        _ => ConvertPartKind::Button,
                    },
                    rect: p.rect.into(),
                    text: p.text.clone(),
                    detail: p.detail.clone(),
                    name: p.name.clone(),
                    selected: p.selected == Some(true),
                    enabled: p.enabled,
                    primary: p.primary,
                    hovered: c.hot == Some(p.part) && p.enabled,
                    pressed: c.pressed == Some(p.part) && p.enabled,
                    focused: focus == Some(p.part),
                    joined: p.joined,
                })
                .collect(),
            blocks: blocks
                .iter()
                .enumerate()
                .map(|(i, b)| ConvertSceneBlock {
                    id: block_id(i),
                    kind: match b.kind {
                        BlockKind::Heading => ConvertBlockKind::Heading,
                        BlockKind::Line => ConvertBlockKind::Line,
                        BlockKind::Path => ConvertBlockKind::Path,
                        BlockKind::Note => ConvertBlockKind::Note,
                        BlockKind::Warning => ConvertBlockKind::Warning,
                        BlockKind::Progress(share) => ConvertBlockKind::Progress {
                            share: share.clamp(0.0, 1.0).into(),
                        },
                    },
                    rect: b.rect.into(),
                    text: b.text.clone(),
                    shown: match b.kind {
                        BlockKind::Path => self.cut(&b.text, b.rect.w),
                        _ => b.text.clone(),
                    },
                })
                .collect(),
            order,
            frames: c.frames().into_iter().map(Into::into).collect(),
            focus: focus.map(part_id),
            custom_sides: c
                .custom_sides()
                .into_iter()
                .map(|(id, text)| ConvertSide {
                    id: named(id),
                    text,
                })
                .collect(),
        }
    }
}

fn path_bufs(paths: Vec<String>) -> Vec<PathBuf> {
    paths.into_iter().map(PathBuf::from).collect()
}

#[uniffi::export]
impl Converter {
    /// The session, made when the panel is first opened. `ffmpeg_path` is the bundled `ffmpeg` (without it nothing is
    /// offered), `cache_dir` keeps the list of unfinished files, `settings` holds what was chosen last.
    #[uniffi::constructor]
    pub fn new(
        libmpv_path: String,
        ffmpeg_path: Option<String>,
        cache_dir: String,
        settings: Settings,
        host: Arc<dyn ConvertHost>,
    ) -> Arc<Self> {
        let tools = Tools {
            ffmpeg: ffmpeg_path.map(PathBuf::from),
            mpv: MpvLib::load(Path::new(&libmpv_path))
                .map_err(|e| log::warn!("convert: files cannot be read: {e}"))
                .ok(),
            cache_dir: PathBuf::from(cache_dir),
        };
        let session = Session::new(tools, settings.into_core().convert_saved());
        let waker = Arc::clone(&host);
        session.set_waker(move || waker.changed());
        Arc::new(Self {
            state: Mutex::new(State {
                session: Some(session),
                panel: None,
                pointer: None,
                drawn: None,
                player: None,
            }),
            host,
        })
    }

    // The panel.

    /// The panel is shown, `height` points tall; `current` is the open file. `keyboard` when it was opened with the
    /// keyboard, so that it shows its focus.
    pub fn open(&self, current: Option<String>, height: f64, keyboard: bool) {
        let texts = self.texts();
        self.with(|s| {
            let Some(session) = s.session.as_mut() else {
                return;
            };
            session.panel_opened(current.as_deref().map(Path::new));
            let mut panel = ConvertPanel::new(session.view(), SETTINGS_W, height as f32, texts);
            panel.focus_visible = keyboard;
            s.panel = Some(Owned(panel));
            s.pointer = None;
        });
    }

    /// The panel was opened, or the open file or its sound track changed: the track `player` is
    /// playing is the one converted. `None` with no file open.
    pub fn hear(&self, player: Option<Arc<Player>>) {
        self.with(|s| {
            s.player = player.map(|p| Arc::clone(&p.inner));
            s.hear();
            s.sync();
        });
    }

    /// The panel is gone; a batch goes on.
    pub fn close(&self) {
        self.with(|s| {
            s.panel = None;
            s.player = None;
            if let Some(session) = s.session.as_mut() {
                session.panel_closed();
            }
        });
    }

    /// The panel as it is now; `None` while it is closed.
    pub fn scene(&self) -> Option<ConvertScene> {
        self.with(|s| s.panel().map(|panel| self.scene_of(panel)))
    }

    pub fn set_height(&self, height: f64) {
        self.with(|s| {
            if let Some(panel) = s.panel() {
                panel.set_size(SETTINGS_W, height as f32);
            }
        });
    }

    /// The interface language changed: the panel is laid out again, where it was.
    pub fn texts_changed(&self) {
        let texts = self.texts();
        self.with(|s| {
            let (Some(session), Some(old)) = (&s.session, &s.panel) else {
                return;
            };
            let mut panel = ConvertPanel::new(session.view(), SETTINGS_W, old.0.height, texts);
            panel.focus = old.0.focus;
            panel.focus_visible = old.0.focus_visible;
            panel.scroll = old.0.scroll;
            panel.scroll_by(0.0);
            s.panel = Some(Owned(panel));
        });
    }

    // The pointer, in points of the panel from its top left corner.

    /// The pointer moved; `inside` when it is on the panel. Whether something of the panel changed.
    pub fn pointer_move(&self, x: f64, y: f64, inside: bool) -> bool {
        self.with(|s| {
            s.pointer = inside.then_some((x as f32, y as f32));
            s.hover()
        })
    }

    pub fn pointer_down(&self, x: f64, y: f64) {
        self.with(|s| {
            if let Some(panel) = s.panel() {
                panel.pressed = panel.hit(x as f32, y as f32);
            }
        });
    }

    /// The button went up: the part it went down on is used when the pointer is still there.
    pub fn pointer_up(&self, x: f64, y: f64) -> Option<ConvertAction> {
        self.with(|s| {
            let panel = s.panel()?;
            let part = panel.pressed.take()?;
            if panel.hit(x as f32, y as f32) != Some(part) {
                return None;
            }
            let outcome = panel.click(part);
            s.apply(outcome)
        })
    }

    /// Scrolls down by `delta` points.
    pub fn wheel(&self, delta: f64) {
        self.with(|s| {
            if let Some(panel) = s.panel() {
                panel.scroll_by(delta as f32);
            }
            s.hover();
        });
    }

    // The keyboard and assistive technology.

    pub fn key(&self, key: ConvertKey, repeating: bool) -> ConvertInput {
        let ignored = ConvertInput {
            taken: false,
            action: None,
        };
        let used = |action| ConvertInput {
            taken: true,
            action,
        };
        self.with(|s| {
            let Some(panel) = s.panel() else {
                return ignored;
            };
            let scroll = match key {
                ConvertKey::Escape => return used(Some(ConvertAction::Close)),
                ConvertKey::PageUp => Some(Scroll::Page(-1)),
                ConvertKey::PageDown => Some(Scroll::Page(1)),
                ConvertKey::Home => Some(Scroll::Home),
                ConvertKey::End => Some(Scroll::End),
                _ => None,
            };
            if let Some(scroll) = scroll {
                panel.scroll_key(scroll);
                s.hover();
                return used(None);
            }
            let key = match key {
                ConvertKey::Left => PanelKey::Left,
                ConvertKey::Right => PanelKey::Right,
                ConvertKey::Up => PanelKey::Up,
                ConvertKey::Down => PanelKey::Down,
                ConvertKey::Tab => PanelKey::Tab { backwards: false },
                ConvertKey::BackTab => PanelKey::Tab { backwards: true },
                _ => PanelKey::Activate,
            };
            // With no focus shown, Return and Space keep what they do in the player.
            if !panel.takes(key) {
                return ignored;
            }
            // A held Return or Space acts once.
            if repeating && key == PanelKey::Activate {
                return used(None);
            }
            let outcome = panel.key(key);
            used(s.apply(outcome))
        })
    }

    /// Presses the part with this id. `taken` when it is there to be used.
    pub fn press(&self, id: String) -> ConvertInput {
        self.with(|s| {
            let found = s.panel().and_then(|panel| {
                let part = panel
                    .parts()
                    .into_iter()
                    .find(|p| p.enabled && part_id(p.part) == id)?
                    .part;
                Some(panel.click(part))
            });
            let taken = found.is_some();
            let action = found.and_then(|outcome| s.apply(outcome));
            ConvertInput { taken, action }
        })
    }

    /// Moves the keyboard to the part with this id. Whether it is there.
    pub fn focus_part(&self, id: String) -> bool {
        self.with(|s| {
            s.panel().is_some_and(|panel| {
                let part = panel.parts().into_iter().find(|p| part_id(p.part) == id);
                part.is_some_and(|p| panel.focus_part(p.part))
            })
        })
    }

    // What the pickers and the drags give.

    pub fn add(&self, paths: Vec<String>) {
        let paths = path_bufs(paths);
        self.change(|session| {
            session.add(&paths);
        });
    }

    pub fn add_folders(&self, paths: Vec<String>) {
        self.change(|session| {
            for folder in path_bufs(paths) {
                session.add_folder(&folder);
            }
        });
    }

    /// The new files go into `path`.
    pub fn set_folder(&self, path: String) {
        self.change(|session| session.set_destination(Destination::Folder(path.into())));
    }

    /// Whether dropping `paths` on the panel would do anything.
    pub fn takes(&self, paths: Vec<String>) -> bool {
        let paths = path_bufs(paths);
        self.with(|s| s.session.as_ref().is_some_and(|x| x.takes(&paths)))
    }

    pub fn drop_paths(&self, paths: Vec<String>) {
        let paths = path_bufs(paths);
        self.change(|session| {
            session.drop_paths(&paths);
        });
    }

    /// `settings` with what the panel chose: the formats, the qualities, the sizes and the folder.
    pub fn keep(&self, settings: Settings) -> Settings {
        let Some(saved) = self.with(|s| s.session.as_ref().map(Session::saved)) else {
            return settings;
        };
        let mut core = settings.into_core();
        core.keep_convert(&saved);
        core.into()
    }

    // The batch.

    /// How long to wait before [`Converter::poll`], in seconds, so that the panel changes once a frame at most; `None`
    /// to call it at once.
    pub fn wake_wait(&self) -> Option<f64> {
        let drawn = self.with(|s| s.drawn);
        frame_wait(drawn, Instant::now()).map(|wait| wait.as_secs_f64())
    }

    /// Takes in what the threads of the session have done, and says what is to be told.
    pub fn poll(&self) -> Vec<ConvertNotice> {
        self.with(|s| {
            let Some(session) = s.session.as_mut() else {
                return Vec::new();
            };
            let notices = session.poll();
            s.drawn = Some(Instant::now());
            s.sync();
            notices
                .into_iter()
                .map(|notice| {
                    let (text, problem) = finished_notice(notice, &by_id);
                    ConvertNotice {
                        text,
                        problem,
                        cannot_write: notice == Notice::CannotWrite,
                    }
                })
                .collect()
        })
    }

    /// Whether a batch runs: the Mac stays awake for it.
    pub fn running(&self) -> bool {
        self.with(|s| s.session.as_ref().is_some_and(Session::running))
    }

    /// Whether a batch runs or is about to: quitting would stop it.
    pub fn busy(&self) -> bool {
        self.with(|s| s.session.as_ref().is_some_and(Session::busy))
    }

    /// Whether a video plays or is cast, which leaves the batch less of the graphics card.
    pub fn set_playing(&self, playing: bool) {
        self.with(|s| {
            if let Some(session) = s.session.as_mut() {
                session.set_playing(playing);
            }
        });
    }

    pub fn cancel(&self) {
        self.change(Session::cancel);
    }

    /// Ends the session: a batch is cancelled and given a moment to remove what it was writing. Nothing works after.
    pub fn shutdown(&self) {
        let session = self.with(|s| {
            s.panel = None;
            s.player = None;
            s.session.take()
        });
        drop(session);
    }
}

/// The files that can be converted, by kind: what the picker of files to add offers.
#[uniffi::export]
pub fn convert_input_formats() -> Vec<KindFormats> {
    lc::convert::input_formats()
        .into_iter()
        .map(Into::into)
        .collect()
}
