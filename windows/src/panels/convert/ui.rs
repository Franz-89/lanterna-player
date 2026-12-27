//! The conversion panel on the application side: the session, opening and closing, input, what the
//! user asked for, the wake-ups of the session's threads and the question before closing.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::Instant;

use lanterna_core::convert::{Destination, Notice, Session, Tools, View};
use lanterna_core::engine::mpv::MpvLib;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    IsIconic, KillTimer, PostMessageW, SW_RESTORE, SetTimer, ShowWindow,
};

use super::{
    BlockKind, ConvertPanel, Outcome, Part, drop_target, finished_notice, frame_wait, newly_said,
};
use crate::app::{
    App, TIMER_CONVERT, WM_CONVERT, WM_CONVERT_CLOSE, WM_CONVERT_DROP, WM_FILE_PICKED,
};
use crate::controls::osd::Osd;
use crate::dialogs::{self, Buttons, PickKind};
use crate::draw::gfx::Result;
use crate::draw::{SettingsUi, Ui};
use crate::input::{Mods, text_of};
use crate::panels::overlay::OverlayKind;
use crate::panels::overlay_input::{OverlayModel, nav_key, scroll_key};
use crate::panels::settings::settings_panel::{PanelKey, PanelKind, panel_texts, rows_panel};
use crate::platform::show_in_folder::show_in_folder;
use crate::platform::sleep_guard::{Hold, SleepGuard};
use crate::theme;

impl Ui {
    pub fn open_convert(&mut self, view: View) -> Result<()> {
        let height = self.settings_rect_px().h / self.scale;
        let panel = ConvertPanel::new(view, theme::SETTINGS_W, height, panel_texts());
        self.replace_overlay(|_, t| SettingsUi {
            convert: Some(panel),
            ..SettingsUi::bare(rows_panel(PanelKind::Settings, Vec::new(), height), t)
        })
    }

    pub fn convert_ref(&self) -> Option<&ConvertPanel> {
        self.settings.as_ref()?.convert.as_ref()
    }

    pub fn convert_mut(&mut self) -> Option<&mut ConvertPanel> {
        self.settings.as_mut()?.convert.as_mut()
    }

    pub fn convert_hit(&self, x_px: i32, y_px: i32) -> Option<Option<Part>> {
        let panel = self.convert_ref()?;
        self.overlay_hit(x_px, y_px, |x, y| panel.hit(x, y))
    }
}

/// Files let go, and where in client pixels.
type Dropped = (Vec<PathBuf>, (i32, i32));

thread_local! {
    /// What a drag let go, until the message that takes it in.
    static DROPPED: RefCell<Option<Dropped>> = const { RefCell::new(None) };
}

impl OverlayModel for ConvertPanel {
    type Part = Part;
    fn hot_mut(&mut self) -> &mut Option<Part> {
        &mut self.hot
    }
    fn pressed_mut(&mut self) -> &mut Option<Part> {
        &mut self.pressed
    }
    fn wheel_scroll(&mut self, delta: f32) {
        self.scroll_by(delta);
    }
}

impl App {
    /// The session, made at the first use: the start of the app does nothing for the conversion.
    fn convert_session(&mut self) -> &mut Session {
        let App {
            convert,
            settings,
            libmpv,
            thumb_dir,
            data_dir,
            hwnd,
            ..
        } = self;
        convert.session.get_or_insert_with(|| {
            let tools = Tools {
                ffmpeg: crate::speech::procs::bundled_ffmpeg().filter(|p| p.is_file()),
                mpv: MpvLib::load(libmpv)
                    .map_err(|e| log::warn!("convert: files cannot be read: {e}"))
                    .ok(),
                cache_dir: thumb_dir
                    .parent()
                    .map_or_else(|| data_dir.clone(), Path::to_path_buf),
            };
            let session = Session::new(tools, settings.convert_saved());
            let window = hwnd.0 as isize;
            session.set_waker(move || {
                // SAFETY: posting to our own window; a destroyed one only makes the call fail.
                unsafe {
                    let _ = PostMessageW(
                        Some(HWND(window as *mut _)),
                        WM_CONVERT,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            });
            session
        })
    }

    fn convert_heard(&self) -> Option<(Vec<PathBuf>, Option<i64>)> {
        let player = self.engine.player().filter(|_| self.has_media)?;
        player.heard_audio()
    }

    /// The open file or its sound track changed: the open panel says what a conversion of it
    /// loses with that track.
    pub(crate) fn convert_hear(&mut self) {
        if !self.convert_open {
            return;
        }
        let heard = self.convert_heard();
        self.convert_session().set_open_file(heard);
        self.convert_sync();
    }

    pub(crate) fn open_convert(&mut self) {
        if self.convert_open || self.win.is_pip() || self.ui.is_none() {
            return;
        }
        if self.leave_editor_for(App::open_convert) {
            return;
        }
        let current = self
            .info
            .as_ref()
            .filter(|_| self.has_media)
            .map(|info| PathBuf::from(&info.path));
        self.convert_session().panel_opened(current.as_deref());
        let heard = self.convert_heard();
        self.convert_session().set_open_file(heard);
        self.convert.from_start = self.empty_visible();
        // Opened from a button that has the keyboard focus, the panel shows its own.
        let keyboard = self.focus_visible && self.focus.is_some();
        self.show_overlay(OverlayKind::Convert, |app| {
            let view = app.convert_session().view();
            app.with_ui(|ui| ui.open_convert(view));
            if let Some(panel) = app.convert_model() {
                panel.focus_visible = keyboard;
            }
        });
        self.convert_take_drags();
    }

    /// Lets the pointer of a drag over the panel say whether a drop would do anything.
    fn convert_take_drags(&self) {
        let hwnd = self.hwnd;
        let takes = Box::new(|paths: &[PathBuf], (x, y)| {
            // A busy app cannot be asked: the drop finds out.
            crate::app::with_app(|app| app.convert_takes_drop(paths, x, y)).unwrap_or(true)
        });
        let window = hwnd.0 as isize;
        let deliver = Box::new(move |paths, at| {
            DROPPED.with_borrow_mut(|dropped| *dropped = Some((paths, at)));
            // Taken in from the loop, so that the source of the drag is not kept waiting.
            // SAFETY: posting to our own window; a destroyed one only makes the call fail.
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(window as *mut _)),
                    WM_CONVERT_DROP,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        });
        if let Err(e) = drop_target::register(hwnd, takes, deliver) {
            log::warn!("convert: drags are not answered: {e}");
        }
    }

    fn convert_takes_drop(&self, paths: &[PathBuf], x: i32, y: i32) -> bool {
        // Elsewhere in the window, files are opened.
        !self.convert_over(x, y)
            || self
                .convert
                .session
                .as_ref()
                .is_some_and(|session| session.takes(paths))
    }

    fn convert_over(&self, x: i32, y: i32) -> bool {
        self.convert_open
            && self
                .ui
                .as_ref()
                .is_some_and(|ui| ui.settings_rect_px().contains(x as f32, y as f32))
    }

    pub(crate) fn on_convert_drop(&mut self) {
        if let Some((paths, (x, y))) = DROPPED.take() {
            self.files_dropped(paths, x, y);
        }
    }

    /// The panel left the overlay; the batch, if one runs, goes on.
    pub(crate) fn convert_panel_closed(&mut self) {
        if std::mem::take(&mut self.convert_open) {
            drop_target::revoke(self.hwnd);
            if let Some(session) = self.convert.session.as_mut() {
                session.panel_closed();
            }
        }
    }

    /// Tells the session whether a video plays or is cast, which leaves the batch less of the computer.
    pub(crate) fn convert_playing(&mut self) {
        let playing = self.plays_video();
        if let Some(session) = self.convert.session.as_mut() {
            session.set_playing(playing);
        }
    }

    /// Hands the session as it is now to the panel and to what follows it.
    fn convert_sync(&mut self) {
        self.convert_playing();
        let Some(session) = self.convert.session.as_ref() else {
            return;
        };
        if session.running() {
            self.convert
                .awake
                .get_or_insert_with(|| SleepGuard::new(Hold::System));
        } else {
            self.convert.awake = None;
        }
        if !self.convert_open {
            return;
        }
        let view = session.view();
        let listening = crate::a11y::uia::clients_are_listening();
        let before = listening.then(|| self.convert_snapshots());
        let asked_before = self.convert_cannot_write_said();
        let mut said = Vec::new();
        self.with_ui(|ui| {
            if let Some(panel) = ui.convert_mut() {
                let before = panel.custom_sides();
                panel.update(view);
                said = newly_said(&before, &panel.custom_sides());
            }
            Ok(())
        });
        self.dirty_settings = true;
        if let Some(before) = before {
            self.convert_raise(&before);
            for text in said {
                self.uia_announce(&text);
            }
            if !asked_before && self.convert_cannot_write_said() {
                self.uia_announce(text_of("convert_cannot_write"));
            }
        }
        // Another part may now lie under a pointer that did not move.
        if self.mouse_inside {
            let (x, y) = self.mouse;
            self.overlay_hover(x, y, Ui::convert_hit, Self::convert_model);
        }
    }

    fn convert_cannot_write_said(&self) -> bool {
        let text = text_of("convert_cannot_write");
        self.ui
            .as_ref()
            .and_then(Ui::convert_ref)
            .is_some_and(|panel| {
                panel
                    .blocks()
                    .iter()
                    .any(|b| b.kind == BlockKind::Warning && b.text == text)
            })
    }

    /// A thread of the session has something: it is taken in now, or with the next frame.
    pub fn on_convert_wake(&mut self) {
        match frame_wait(self.convert.drawn, Instant::now()) {
            // SAFETY: plain timer call on our own window.
            Some(wait) => unsafe {
                SetTimer(
                    Some(self.hwnd),
                    TIMER_CONVERT,
                    wait.as_millis().max(1) as u32,
                    None,
                );
            },
            None => self.on_convert_frame(),
        }
    }

    pub fn on_convert_frame(&mut self) {
        // SAFETY: plain timer call on our own window.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_CONVERT);
        }
        if self.shutting_down {
            return;
        }
        let Some(session) = self.convert.session.as_mut() else {
            return;
        };
        self.convert.drawn = Some(Instant::now());
        let notices: Vec<Notice> = session.poll();
        self.convert_sync();
        for notice in notices {
            // The open panel shows it, and announces it with what it shows.
            if notice == Notice::CannotWrite && self.convert_open {
                continue;
            }
            let (text, problem) = finished_notice(notice, &text_of);
            if self.convert_open {
                self.uia_announce(&text);
            } else if problem {
                self.osd(Osd::warning(Osd::Message(text)));
            } else {
                self.osd(Osd::Message(text));
            }
        }
        self.flush();
    }

    pub(crate) fn convert_outcome(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::None => {}
            Outcome::Close => self.close_settings(),
            Outcome::AddFiles => {
                dialogs::pick_file(self.hwnd, WM_FILE_PICKED, PickKind::ConvertFiles)
            }
            Outcome::AddFolder => {
                // The dialog starts in the folder of the open file.
                let start = self
                    .info
                    .as_ref()
                    .filter(|_| self.has_media)
                    .and_then(|info| Path::new(&info.path).parent())
                    .map(Path::to_path_buf);
                dialogs::pick_folder(self.hwnd, WM_FILE_PICKED, PickKind::ConvertFolder, start);
            }
            Outcome::ChooseFolder => {
                let chosen = self.settings.convert_folder.clone();
                dialogs::pick_folder(self.hwnd, WM_FILE_PICKED, PickKind::ConvertTarget, chosen);
            }
            outcome @ (Outcome::Choose(..) | Outcome::Quality(..) | Outcome::Size(..)) => {
                if self.convert_session().take(&outcome) {
                    self.convert_keep();
                }
            }
            Outcome::Beside => {
                self.convert_session().set_destination(Destination::Beside);
                self.convert_keep();
            }
            Outcome::Convert => {
                let heard = self.convert_heard();
                super::start(self.convert_session(), heard);
                self.convert_keep();
            }
            Outcome::Cancel => self.convert_session().cancel(),
            Outcome::ShowFolder(file) => show_in_folder(file),
            Outcome::Again => self.convert_session().clear(),
        }
        self.convert_sync();
        self.dirty_settings = true;
    }

    /// Saves the choices and the destination when they changed.
    fn convert_keep(&mut self) {
        let saved = self.convert_session().saved();
        let before = self.settings.clone();
        self.settings.keep_convert(&saved);
        if self.settings != before {
            self.commit_settings(false);
        }
    }

    /// What one of the pickers of the panel gave back.
    pub(crate) fn convert_picked(&mut self, kind: PickKind, paths: Vec<PathBuf>) {
        match kind {
            PickKind::ConvertFiles => {
                self.convert_session().add(&paths);
            }
            PickKind::ConvertFolder => {
                for folder in paths {
                    self.convert_session().add_folder(&folder);
                }
            }
            PickKind::ConvertTarget => {
                if let Some(folder) = paths.into_iter().next() {
                    self.convert_session()
                        .set_destination(Destination::Folder(folder));
                    self.convert_keep();
                }
            }
            PickKind::Media | PickKind::Subtitles | PickKind::Lut => return,
        }
        self.convert_sync();
        self.flush();
    }

    /// Files dropped at a client-pixel point: true when they went on the open panel.
    pub(crate) fn convert_drop(&mut self, paths: &[PathBuf], x: i32, y: i32) -> bool {
        let on_panel = self.convert_over(x, y);
        if on_panel {
            self.convert_session().drop_paths(paths);
            self.convert_sync();
            self.flush();
        }
        on_panel
    }

    pub(crate) fn convert_model(&mut self) -> Option<&mut ConvertPanel> {
        self.ui.as_mut().and_then(Ui::convert_mut)
    }

    pub(crate) fn convert_hover(&mut self, x: i32, y: i32) {
        self.overlay_hover(x, y, Ui::convert_hit, Self::convert_model);
    }

    pub(crate) fn convert_button_down(&mut self, x: i32, y: i32) -> bool {
        self.overlay_press(x, y, Ui::convert_hit, Self::convert_model)
    }

    pub(crate) fn convert_button_up(&mut self, x: i32, y: i32) -> bool {
        let Some((part, still_over)) =
            self.overlay_release(x, y, Ui::convert_hit, Self::convert_model)
        else {
            return false;
        };
        self.dirty_settings = true;
        if still_over && let Some(outcome) = self.convert_model().map(|m| m.click(part)) {
            self.convert_outcome(outcome);
            self.notify_focus_changed();
        }
        true
    }

    pub(crate) fn convert_capture_lost(&mut self) {
        self.overlay_capture_lost(Self::convert_model);
    }

    pub(crate) fn convert_wheel(&mut self, delta: i32) -> bool {
        self.overlay_wheel(delta, Ui::convert_hit, Self::convert_model)
    }

    pub(crate) fn convert_key(&mut self, vk: u16, mods: Mods, repeat: bool) -> bool {
        if vk == VK_ESCAPE.0 {
            self.close_settings();
            return true;
        }
        if mods.primary || mods.alt {
            return false;
        }
        if let Some(scroll) = scroll_key(vk) {
            if let Some(m) = self.convert_model() {
                m.scroll_key(scroll);
            }
            self.dirty_settings = true;
            return true;
        }
        let Some(key) = nav_key(vk, mods) else {
            return false;
        };
        // With no focus shown, Enter and Space keep what they do in the player.
        if self.convert_model().is_some_and(|m| !m.takes(key)) {
            return false;
        }
        // A held Enter or Space acts once.
        if repeat && key == PanelKey::Activate {
            return true;
        }
        if let Some(outcome) = self.convert_model().map(|m| m.key(key)) {
            self.dirty_settings = true;
            self.convert_outcome(outcome);
        }
        self.notify_focus_changed();
        true
    }

    /// Whether closing the window has to wait for the user: a batch runs, or is about to, and has
    /// not been given up.
    pub(crate) fn convert_holds_close(&mut self) -> bool {
        let busy = self.convert.session.as_ref().is_some_and(Session::busy);
        if !busy || self.convert.agreed {
            return false;
        }
        if self.convert.asking {
            return true;
        }
        let window = self.hwnd.0 as isize;
        // SAFETY: plain calls on our own window; a minimised one would hide the question.
        unsafe {
            if IsIconic(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, SW_RESTORE);
            }
        }
        let text = text_of("convert_close_question");
        let asked = std::thread::Builder::new()
            .name("lanterna-convert-close".into())
            .spawn(move || {
                let owner = HWND(window as *mut _);
                let agreed = dialogs::ask(owner, text, Buttons::YesNo);
                // SAFETY: posting to our own window; a destroyed one only makes the call fail.
                unsafe {
                    let _ = PostMessageW(
                        Some(owner),
                        WM_CONVERT_CLOSE,
                        WPARAM(usize::from(agreed)),
                        LPARAM(0),
                    );
                }
            });
        // With no thread to ask on, the window closes.
        self.convert.asking = asked.is_ok();
        self.convert.asking
    }

    pub fn on_convert_close_answer(&mut self, agreed: bool) {
        self.convert.asking = false;
        if agreed {
            self.convert.agreed = true;
            self.request_close();
        }
    }

    /// Stops the batch and returns at once: Windows is ending the session.
    pub(crate) fn convert_stop(&mut self) {
        if let Some(session) = self.convert.session.as_mut() {
            session.cancel();
        }
    }

    /// Ends the session with the window: a batch is cancelled and given a moment to remove what it
    /// was writing.
    pub(crate) fn convert_shutdown(&mut self) {
        if self.convert_open {
            drop_target::revoke(self.hwnd);
        }
        self.convert.session = None;
        self.convert.awake = None;
    }
}
