//! The conversion panel on the window side: the session, opening and closing, what the user asked
//! for, the wake-ups of the session's threads, drops and the question before closing.
//!
//! In the Flatpak the pickers and the drops give files lent by the document portal. Sources are
//! turned back into their real paths, away from the main loop; the folder chosen for the new files
//! stays as it was lent, which is how it can be written although the sandbox reads the host only.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use lanterna_core::convert::{Destination, Notice, Session, Tools};
use lanterna_core::engine::mpv::MpvLib;
use lanterna_core::panels::Scroll;

use super::{
    BlockId, CloseStep, ConvertPanel, Outcome, Reveal, close_step, finished_notice, frame_wait,
    newly_said, picker_types, reveal_target,
};
use crate::app::state::{ACTIVE, Inner, alive};
use crate::cast::SleepGuard;
use crate::dialogs::confirm::{self, Buttons};
use crate::dialogs::open;
use crate::i18n;
use crate::input::text_of;
use crate::panels::panel::Panel;
use crate::panels::settings;
use crate::panels::settings::PanelKey as ModelKey;
use crate::platform::{inhibit, portal};
use crate::theme;

/// What the sources a picker or a drop gave are for.
#[derive(Clone, Copy)]
enum Sources {
    Add,
    Folders,
    Drop,
}

/// Runs `f` on the window, on the main loop.
fn on_window(f: impl FnOnce(&Rc<Inner>)) {
    if let Some(inner) = ACTIVE.with(|a| a.borrow().upgrade()) {
        f(&inner);
    }
}

impl Inner {
    /// Calls `f` on the session, made at the first use: the start of the app does nothing for the
    /// conversion. `f` must not call back into the window.
    fn with_session<R>(&self, f: impl FnOnce(&mut Session) -> R) -> R {
        let mut state = self.convert.borrow_mut();
        let session = state.session.get_or_insert_with(|| {
            let tools = Tools {
                ffmpeg: crate::cast::find_ffmpeg(),
                mpv: MpvLib::load(&crate::app::startup::libmpv_path())
                    .map_err(|e| log::warn!("convert: files cannot be read: {e}"))
                    .ok(),
                cache_dir: glib::user_cache_dir().join("Lanterna"),
            };
            let mut session = Session::new(tools, self.controller.settings().convert_saved());
            session.set_lent_folders(portal::is_lent_file_folder);
            session.set_waker(|| {
                glib::idle_add_once(|| on_window(Inner::convert_wake));
            });
            session
        });
        f(session)
    }

    pub(crate) fn convert_showing(&self) -> bool {
        self.panel_open()
            && self
                .layer
                .read(|m| matches!(m.panel, Some(Panel::Convert(_))))
    }

    fn convert_heard(&self) -> Option<(Vec<PathBuf>, Option<i64>)> {
        let wanted = self.s.borrow().wanted;
        self.controller.player().filter(|_| wanted)?.heard_audio()
    }

    /// The open file or its sound track changed: the open panel says what a conversion of it
    /// loses with that track.
    pub(crate) fn convert_hear(self: &Rc<Self>) {
        if !self.convert_showing() {
            return;
        }
        let heard = self.convert_heard();
        self.with_session(|session| session.set_open_file(heard));
        self.convert_sync();
    }

    /// The same when the player's state says another file or track.
    pub(crate) fn convert_sound_state(self: &Rc<Self>, path: Option<&str>, track: Option<i64>) {
        let changed = {
            let sound = &mut self.convert.borrow_mut().sound;
            let changed = sound.0.as_deref() != path || sound.1 != track;
            if changed {
                *sound = (path.map(str::to_owned), track);
            }
            changed
        };
        if changed {
            self.convert_hear();
        }
    }

    /// The menu entry and the button of the start screen.
    pub(crate) fn open_convert(self: &Rc<Self>) {
        if crate::pip::is_pip() || self.convert_showing() {
            return;
        }
        if self.leave_editor_for(|i| i.open_convert()) {
            return;
        }
        let wanted = self.s.borrow().wanted;
        let current = self
            .controller
            .media()
            .filter(|_| wanted)
            .map(|media| PathBuf::from(&media.path));
        let from_start = self.empty.is_shown();
        // Opened from a button that has the keyboard focus, the panel shows its own.
        let keyboard = from_start && self.empty.has_visible_focus();
        let heard = self.convert_heard();
        let view = self.with_session(|session| {
            session.panel_opened(current.as_deref());
            session.set_open_file(heard);
            session.view()
        });
        let texts = settings::panel_texts(&self.layer);
        self.show_panel(|height| {
            let mut panel = ConvertPanel::new(view, theme::SETTINGS_W, height, texts);
            panel.focus_visible = keyboard;
            Panel::Convert(Box::new(panel))
        });
        {
            let mut state = self.convert.borrow_mut();
            state.from_start = from_start;
            if let Some(drops) = &state.drops {
                drops.set_preload(true);
            }
        }
        self.convert_sync();
    }

    /// The panel left the side slot; the batch, if one runs, goes on. True when it had been opened
    /// on the start screen.
    pub(crate) fn convert_panel_left(&self) -> bool {
        let mut state = self.convert.borrow_mut();
        if let Some(session) = state.session.as_mut() {
            session.panel_closed();
        }
        if let Some(drops) = &state.drops {
            drops.set_preload(false);
        }
        std::mem::take(&mut state.from_start)
    }

    /// Tells the session whether a video plays or is cast, which leaves the batch less of the computer.
    pub(crate) fn convert_playing(&self) {
        if self.convert.borrow().session.is_none() {
            return;
        }
        let playing = self.cast_active() || inhibit::plays_picture(&self.controller);
        if let Some(session) = self.convert.borrow_mut().session.as_mut() {
            session.set_playing(playing);
        }
    }

    /// Hands the session as it is now to the panel and to what follows it.
    pub(crate) fn convert_sync(self: &Rc<Self>) {
        let showing = self.convert_showing();
        self.convert_playing();
        let view = {
            let mut state = self.convert.borrow_mut();
            let Some(session) = state.session.as_ref() else {
                return;
            };
            let running = session.running();
            let view = showing.then(|| session.view());
            if !running {
                state.awake = None;
            } else if state.awake.is_none() {
                state.awake = Some(SleepGuard::new(
                    self.window.application(),
                    Some(self.window.upcast_ref::<gtk::Window>()),
                    text_of("convert_title"),
                ));
            }
            view
        };
        let Some(view) = view else { return };
        let refused = || {
            self.layer.read(|m| {
                matches!(&m.panel, Some(Panel::Convert(panel))
                    if panel.blocks().iter().any(|b| b.id == BlockId::CannotWrite))
            })
        };
        let refused_before = refused();
        let said = self.layer.with(|m| match &mut m.panel {
            Some(Panel::Convert(panel)) => {
                let before = panel.custom_sides();
                panel.update(view);
                newly_said(&before, &panel.custom_sides())
            }
            _ => Vec::new(),
        });
        for text in said {
            self.convert_announce(&text);
        }
        if !refused_before && refused() {
            self.convert_announce(text_of("convert_cannot_write"));
        }
        // Another part may now lie under a pointer that did not move.
        let mouse = self.s.borrow().mouse;
        if let Some((x, y)) = mouse {
            self.panel_hover(x, y);
        }
        self.layer.queue_draw();
    }

    fn convert_announce(&self, text: &str) {
        if let Some((say, priority)) = crate::a11y::announcement(text, false) {
            self.layer.announce(&say, priority.gtk());
        }
    }

    /// A thread of the session has something: it is taken in now, or with the next frame.
    fn convert_wake(self: &Rc<Self>) {
        let wait = {
            let mut state = self.convert.borrow_mut();
            if state.waiting {
                return;
            }
            let wait = frame_wait(state.drawn, Instant::now());
            state.waiting = wait.is_some();
            wait
        };
        match wait {
            Some(wait) => {
                let weak = Rc::downgrade(self);
                glib::timeout_add_local_once(wait, move || alive(&weak, Inner::convert_frame));
            }
            None => self.convert_frame(),
        }
    }

    fn convert_frame(self: &Rc<Self>) {
        let closing = self.s.borrow().closing;
        let notices = {
            let mut state = self.convert.borrow_mut();
            state.waiting = false;
            let Some(session) = state.session.as_mut().filter(|_| !closing) else {
                return;
            };
            let notices = session.poll();
            state.drawn = Some(Instant::now());
            notices
        };
        self.convert_sync();
        for notice in notices {
            let showing = self.convert_showing();
            // The open panel shows it, and announces it with what it shows.
            if notice == Notice::CannotWrite && showing {
                continue;
            }
            let (text, problem) = finished_notice(notice, &text_of);
            let render = move || finished_notice(notice, &text_of).0;
            if showing {
                self.convert_announce(&text);
            } else if problem {
                self.osd_warning(render);
            } else {
                self.osd(render, theme::OSD_HOLD);
            }
        }
    }

    pub(crate) fn convert_outcome(self: &Rc<Self>, outcome: Outcome) {
        match outcome {
            Outcome::None => return,
            Outcome::Close => {
                self.close_panel();
                return;
            }
            Outcome::AddFiles => self.convert_pick_files(),
            Outcome::AddFolder => {
                // The dialog starts in the folder of the open file.
                let wanted = self.s.borrow().wanted;
                let start = self
                    .controller
                    .media()
                    .filter(|_| wanted)
                    .and_then(|media| Path::new(&media.path).parent().map(Path::to_path_buf));
                self.select_folder(
                    folder_dialog(text_of("convert_add_folder"), start),
                    |i, folder| i.convert_sources(vec![folder], Sources::Folders),
                    i18n::error_open,
                );
            }
            Outcome::ChooseFolder => {
                let chosen = self.controller.settings().convert_saved().folder;
                self.select_folder(
                    folder_dialog(text_of("convert_choose_folder"), chosen),
                    |i, folder| {
                        i.with_session(|s| s.set_destination(Destination::Folder(folder)));
                        i.convert_keep();
                        i.convert_sync();
                    },
                    i18n::error_open,
                );
            }
            outcome @ (Outcome::Choose(..) | Outcome::Quality(..) | Outcome::Size(..)) => {
                if self.with_session(|s| s.take(&outcome)) {
                    self.convert_keep();
                }
            }
            Outcome::Beside => {
                self.with_session(|s| s.set_destination(Destination::Beside));
                self.convert_keep();
            }
            Outcome::Convert => {
                // The person may have changed the track since the file was listed.
                let heard = self.convert_heard();
                self.with_session(|s| {
                    s.set_open_file(heard);
                    s.start();
                });
                self.convert_keep();
            }
            Outcome::Cancel => self.with_session(Session::cancel),
            Outcome::ShowFolder(file) => show_in_folder(file),
            Outcome::Again => self.with_session(Session::clear),
        }
        self.convert_sync();
    }

    /// Saves the choices and the destination when they changed.
    fn convert_keep(&self) {
        let saved = self.with_session(|s| s.saved());
        let before = self.controller.settings();
        let mut now = before.clone();
        now.keep_convert(&saved);
        if now != before {
            self.controller.update_settings(now);
        }
    }

    fn convert_pick_files(self: &Rc<Self>) {
        let types: Vec<gtk::FileFilter> = picker_types()
            .iter()
            .map(|(name, extensions)| open::filter(name, &[extensions.as_slice()]))
            .collect();
        let all = open::all_files_filter();
        let filters: Vec<&gtk::FileFilter> = types.iter().chain(std::iter::once(&all)).collect();
        self.pick_files(
            open::file_dialog(text_of("convert_add_files"), &filters),
            |i, paths| i.convert_sources(paths, Sources::Add),
            i18n::error_open,
        );
    }

    /// Hands sources to the session under their real paths. Finding those asks the portal and the
    /// disk, so lent files are looked up on another thread.
    fn convert_sources(self: &Rc<Self>, paths: Vec<PathBuf>, what: Sources) {
        if !paths.iter().any(|path| portal::is_document(path)) {
            self.convert_take(paths, what);
            return;
        }
        std::thread::spawn(move || {
            let paths = portal::host_paths(paths);
            glib::idle_add_once(move || on_window(|i| i.convert_take(paths, what)));
        });
    }

    fn convert_take(self: &Rc<Self>, paths: Vec<PathBuf>, what: Sources) {
        self.with_session(|session| match what {
            Sources::Add => {
                session.add(&paths);
            }
            Sources::Folders => {
                for folder in &paths {
                    session.add_folder(folder);
                }
            }
            Sources::Drop => {
                session.drop_paths(&paths);
            }
        });
        self.convert_sync();
    }

    /// Whether a point of the window is on the open panel.
    fn over_convert(&self, x: f32, y: f32) -> bool {
        self.convert_showing() && self.panel_at().contains(x, y)
    }

    /// What the pointer of a drag says: only over the panel can it say no. `value` is `None`
    /// until what is dragged has been read.
    pub(crate) fn convert_drag(
        &self,
        value: Option<glib::Value>,
        x: f32,
        y: f32,
    ) -> gdk::DragAction {
        let refused = value.filter(|_| self.over_convert(x, y)).is_some_and(|v| {
            let (paths, _) = open::dropped_paths(&v);
            !self.with_session(|session| session.takes(&paths))
        });
        if refused {
            gdk::DragAction::empty()
        } else {
            gdk::DragAction::COPY
        }
    }

    /// Takes a drop that landed on the panel; false when it landed elsewhere.
    pub(crate) fn convert_drop(self: &Rc<Self>, paths: &[PathBuf], x: f32, y: f32) -> bool {
        let on_panel = self.over_convert(x, y);
        if on_panel {
            self.convert_sources(paths.to_vec(), Sources::Drop);
        }
        on_panel
    }

    /// The drop target of the window, to have it read a drag while the panel is open.
    pub(crate) fn convert_watch_drops(&self, target: &gtk::DropTarget) {
        self.convert.borrow_mut().drops = Some(target.clone());
    }

    /// A key while the panel is open; Escape is taken before this.
    pub(crate) fn convert_key(self: &Rc<Self>, key: gdk::Key, shift: bool, repeat: bool) -> bool {
        let scroll = match key {
            gdk::Key::Page_Up | gdk::Key::KP_Page_Up => Some(Scroll::Page(-1)),
            gdk::Key::Page_Down | gdk::Key::KP_Page_Down => Some(Scroll::Page(1)),
            gdk::Key::Home | gdk::Key::KP_Home => Some(Scroll::Home),
            gdk::Key::End | gdk::Key::KP_End => Some(Scroll::End),
            _ => None,
        };
        if let Some(scroll) = scroll {
            self.layer.with(|m| {
                if let Some(Panel::Convert(panel)) = &mut m.panel {
                    panel.scroll_key(scroll);
                }
            });
            self.layer.queue_draw();
            return true;
        }
        let key = match key {
            gdk::Key::Tab => ModelKey::Tab { backwards: shift },
            gdk::Key::ISO_Left_Tab => ModelKey::Tab { backwards: true },
            gdk::Key::Left | gdk::Key::KP_Left => ModelKey::Left,
            gdk::Key::Right | gdk::Key::KP_Right => ModelKey::Right,
            gdk::Key::Up | gdk::Key::KP_Up => ModelKey::Up,
            gdk::Key::Down | gdk::Key::KP_Down => ModelKey::Down,
            gdk::Key::space | gdk::Key::Return | gdk::Key::KP_Enter => ModelKey::Activate,
            _ => return false,
        };
        // With no focus shown, Enter and Space keep what they do in the player.
        let takes = self
            .layer
            .read(|m| matches!(&m.panel, Some(Panel::Convert(panel)) if panel.takes(key)));
        if !takes {
            return false;
        }
        // A held Enter or Space acts once.
        if repeat && key == ModelKey::Activate {
            return true;
        }
        let outcome = self.layer.with(|m| match &mut m.panel {
            Some(Panel::Convert(panel)) => panel.key(key),
            _ => Outcome::None,
        });
        self.layer.queue_draw();
        self.convert_outcome(outcome);
        true
    }

    /// Whether closing the window has to wait for the user: a batch runs, or is about to, and has
    /// not been given up.
    pub(crate) fn convert_holds_close(self: &Rc<Self>) -> bool {
        let step = {
            let mut state = self.convert.borrow_mut();
            let busy = state.session.as_ref().is_some_and(Session::busy);
            let step = close_step(busy, state.agreed, state.asking);
            state.asking |= step == CloseStep::Ask;
            step
        };
        if step == CloseStep::Ask {
            // A minimised window would hide the question.
            self.window.present();
            let weak = Rc::downgrade(self);
            confirm::ask(
                &self.window,
                text_of("convert_close_question"),
                Buttons::YesNo,
                move |agreed| {
                    alive(&weak, |i| {
                        {
                            let mut state = i.convert.borrow_mut();
                            state.asking = false;
                            state.agreed = agreed;
                        }
                        if agreed {
                            i.with_session(Session::cancel);
                            let window = i.window.clone();
                            glib::idle_add_local_once(move || window.close());
                        }
                    })
                },
            );
        }
        step != CloseStep::Close
    }

    /// Ends the session with the application: a batch is cancelled and given a moment to remove
    /// what it was writing.
    pub(crate) fn convert_shutdown(&self) {
        let (session, awake) = {
            let mut state = self.convert.borrow_mut();
            (state.session.take(), state.awake.take())
        };
        drop(session);
        drop(awake);
    }
}

fn folder_dialog(title: &str, start: Option<PathBuf>) -> gtk::FileDialog {
    let dialog = gtk::FileDialog::builder().title(title).modal(true).build();
    if let Some(start) = start {
        dialog.set_initial_folder(Some(&gio::File::for_path(start)));
    }
    dialog
}

/// Shows the new file `file` in the file manager, or the nearest folder that is left of it.
fn show_in_folder(file: PathBuf) {
    std::thread::spawn(move || {
        let target = reveal_target(&file, Path::exists, Path::is_dir);
        glib::idle_add_once(move || match target {
            Some(target) => on_window(|i| reveal(&i.window, target)),
            None => log::warn!("convert: nothing is left to show in a folder"),
        });
    });
}

fn reveal(window: &adw::ApplicationWindow, target: Reveal) {
    match target {
        Reveal::File(file) => {
            let folder = file.parent().map(Path::to_path_buf);
            let parent = window.clone();
            gtk::FileLauncher::new(Some(&gio::File::for_path(&file))).open_containing_folder(
                Some(window),
                gio::Cancellable::NONE,
                move |result| {
                    if let Err(e) = result {
                        match folder {
                            Some(folder) => reveal(&parent, Reveal::Folder(folder)),
                            None => log::warn!("convert: cannot show the file: {e}"),
                        }
                    }
                },
            );
        }
        Reveal::Folder(folder) => {
            gtk::FileLauncher::new(Some(&gio::File::for_path(folder))).launch(
                Some(window),
                gio::Cancellable::NONE,
                |result| {
                    if let Err(e) = result {
                        log::warn!("convert: cannot open the folder: {e}");
                    }
                },
            );
        }
    }
}
