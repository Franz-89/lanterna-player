//! Opening and closing the photo editor, what the player says about it, and what waits for it to close.

use std::sync::Arc;

use lanterna_core::image::save::{EditError, Saved};
use lanterna_core::panels::photo_edit::{
    EditPanel, EditRequest, Page, PartId, Tab, error_id, saved_text,
};
use lanterna_core::{CoreError, EditEnd, EditStart, EditState, MediaProfile};
use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows::Win32::UI::WindowsAndMessaging::{IsIconic, KillTimer, SW_RESTORE, ShowWindow};

use super::{EditNews, Editing, Hold, Session, histogram, requests};
use crate::app::{App, TIMER_EDIT_FOLLOW, TIMER_EDIT_KEYS, TIMER_EDIT_TIP};
use crate::controls::osd::Osd;
use crate::input::text_of;
use crate::panels::overlay::OverlayKind;
use crate::panels::settings::settings_panel::panel_texts;
use crate::video::engine::CoreEvent;
use crate::window::wndproc::set_edit_cursor;

/// Whether what waits for the editor to close still does: a save runs, after which it may close, or the question is
/// open.
pub(super) fn still_leaving(page: Option<Page>, saving: bool) -> bool {
    saving || page == Some(Page::Close)
}

/// What the viewer offers for a picture that is open in the editor: nothing that changes how the picture is shown,
/// other than zoom and pan.
pub(super) fn profile_while_editing(profile: MediaProfile) -> MediaProfile {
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

impl App {
    /// The photo editor is open.
    pub(crate) fn editing(&self) -> bool {
        self.photo_edit.open.is_some()
    }

    /// What applies to the open file now.
    pub(crate) fn profile_now(&self) -> MediaProfile {
        if self.editing() {
            profile_while_editing(self.profile)
        } else {
            self.profile
        }
    }

    pub(crate) fn edit_panel(&self) -> Option<&EditPanel> {
        let editing = self.photo_edit.open.as_ref()?;
        let shown = self.ui.as_ref().and_then(|ui| ui.edit_ref());
        shown.map(|edit| &edit.panel).or(editing.parked.as_ref())
    }

    pub(super) fn edit_panel_mut(&mut self) -> Option<&mut EditPanel> {
        let editing = self.photo_edit.open.as_mut()?;
        let shown = self.ui.as_mut().and_then(|ui| ui.edit_mut());
        shown
            .map(|edit| &mut edit.panel)
            .or(editing.parked.as_mut())
    }

    /// Opens the editor, or asks it to close.
    pub(crate) fn toggle_photo_edit(&mut self) {
        if !self.edit_input(EditPanel::request_close) {
            self.open_photo_edit();
        }
    }

    fn open_photo_edit(&mut self) {
        let ready = self.has_media
            && !self.loading
            && self.profile.edit
            && !self.win.is_pip()
            && !self.cast_active()
            && self.ui.is_some();
        if !ready || self.photo_edit.opening.is_some() {
            return;
        }
        self.photo_edit.last_session += 1;
        let session = self.photo_edit.last_session;
        self.photo_edit.opening = Some(session);
        let events = Arc::clone(&self.events);
        self.engine.run("open the photo editor", move |p| {
            let begun = p.edit_begin().and_then(|start| {
                let state = p.edit_state();
                // Another file was opened in between.
                let state = state.ok_or(EditError::Failed(CoreError::Cancelled))?;
                Ok((start, state))
            });
            events.push(CoreEvent::Edit(EditNews::Begun(session, begun)));
            Ok(())
        });
    }

    /// Forgets an editor that was asked for and is not open yet.
    pub(crate) fn cancel_photo_edit_opening(&mut self) {
        self.photo_edit.opening = None;
    }

    pub(crate) fn on_edit_news(&mut self, news: EditNews) {
        match news {
            EditNews::Begun(session, begun) => self.on_edit_begun(session, begun),
            EditNews::State(session, sent, state) => self.on_edit_state(session, sent, state),
            EditNews::Losses(session, lost) => {
                if self.is_session(session) {
                    self.edit_input(|panel| {
                        panel.ask_overwrite(lost);
                        Vec::new()
                    });
                }
            }
            EditNews::NotSaved(session, error) => {
                if self.is_session(session) {
                    self.edit_save_ended(Some(error));
                }
            }
            EditNews::Histogram(session, histogram) => {
                if self.is_session(session)
                    && let Some(panel) = self.edit_panel_mut()
                {
                    panel.set_histogram(histogram);
                    let shown = panel.wants_histogram();
                    self.dirty_settings |= shown;
                }
            }
            EditNews::Ready(read) => {
                if let Err(error) = read {
                    self.osd(Osd::error(edit_message(&error)));
                }
                // The state says that the automatic values can be asked for.
                self.edit_send(Vec::new());
            }
            EditNews::Saved(result) => self.on_edit_saved(result),
            EditNews::Ended(end) => {
                self.leave_photo_edit_told(false);
                if end == EditEnd::FileChanged {
                    self.osd(Osd::warning(edit_message(&EditError::Changed)));
                }
            }
        }
    }

    /// Closes the editor without a question: its picture is no longer on screen.
    pub(crate) fn leave_photo_edit(&mut self) {
        self.leave_photo_edit_told(true);
    }

    fn leave_photo_edit_told(&mut self, tell: bool) {
        self.cancel_photo_edit_opening();
        if self.editing() {
            self.end_photo_edit(tell);
            self.close_settings();
        }
    }

    fn is_session(&self, session: Session) -> bool {
        let open = self.photo_edit.open.as_ref();
        open.is_some_and(|editing| editing.session == session)
    }

    fn on_edit_begun(
        &mut self,
        session: Session,
        begun: Result<(EditStart, EditState), EditError>,
    ) {
        let wanted = self.photo_edit.opening == Some(session);
        if wanted {
            self.photo_edit.opening = None;
        }
        match begun {
            Err(error) if wanted => {
                log::info!("the photo editor did not open: {error}");
                self.osd(Osd::warning(edit_message(&error)));
            }
            Ok((start, state)) if wanted && !self.win.is_pip() && self.ui.is_some() => {
                self.show_photo_edit(session, &start, state);
            }
            Ok(_) => self.engine.run("close the photo editor", |p| p.edit_end()),
            Err(_) => {}
        }
    }

    fn show_photo_edit(&mut self, session: Session, start: &EditStart, state: EditState) {
        // The compositor gives it the height of the overlay slot.
        let panel = EditPanel::new(start, state, 0.0, panel_texts());
        self.photo_edit.open = Some(Editing::new(session));
        self.end_image_pan();
        self.press = None;
        self.show_overlay(OverlayKind::PhotoEdit, |app| {
            app.with_ui(|ui| ui.open_edit(panel));
        });
        self.place_container();
        self.sync_bar();
        self.flush();
    }

    /// The editor is over: nothing of it is left but the panel that fades out. `tell` when the player does not know
    /// yet. Gives back what waited for it.
    pub(crate) fn end_photo_edit(&mut self, tell: bool) -> Option<super::Next> {
        if tell {
            self.edit_send(vec![EditRequest::Close]);
        }
        let editing = self.photo_edit.open.take()?;
        // SAFETY: plain timer calls on our own window; releasing our own capture.
        unsafe {
            for timer in [TIMER_EDIT_KEYS, TIMER_EDIT_FOLLOW, TIMER_EDIT_TIP] {
                let _ = KillTimer(Some(self.hwnd), timer);
            }
            if editing.hold.is_some() {
                let _ = ReleaseCapture();
            }
        }
        set_edit_cursor(None);
        self.with_ui(|ui| {
            if let Some(edit) = ui.edit_mut() {
                edit.closed = true;
                edit.tip = None;
                edit.crop_dirty.set(true);
            }
            Ok(())
        });
        self.place_container();
        editing.next
    }

    /// Runs `next` once the editor is closed, asking about changes that would be lost. `false` when the editor is not
    /// open: then `next` is dropped and the caller goes on. When the user stays in the editor `next` never runs.
    pub(crate) fn leave_editor_for(&mut self, next: impl FnOnce(&mut App) + 'static) -> bool {
        let Some(editing) = &mut self.photo_edit.open else {
            return false;
        };
        editing.next = Some(Box::new(next));
        // SAFETY: plain calls on our own window; the question has to be seen.
        unsafe {
            if IsIconic(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, SW_RESTORE);
            }
        }
        self.edit_input(EditPanel::request_close)
    }

    /// Gives the panel to `act` and does what it asks for. `false` when the editor is not open.
    pub(crate) fn edit_input(
        &mut self,
        act: impl FnOnce(&mut EditPanel) -> Vec<EditRequest>,
    ) -> bool {
        if !self.editing() {
            return false;
        }
        let before = self.edit_heard();
        let Some(panel) = self.edit_panel_mut() else {
            return false;
        };
        let requests = act(panel);
        self.edit_run(requests);
        self.edit_say_changes(before);
        true
    }

    fn edit_run(&mut self, requests: Vec<EditRequest>) {
        let close = requests.contains(&EditRequest::Close);
        let requests: Vec<_> = requests
            .into_iter()
            .filter(|r| !matches!(r, EditRequest::Close | EditRequest::PickGray(_)))
            .collect();
        if let Some(editing) = &mut self.photo_edit.open {
            editing.saving |= requests.iter().any(|r| matches!(r, EditRequest::Save(_)));
        }
        if !requests.is_empty() {
            self.edit_send(requests);
        }
        if close {
            let next = self.end_photo_edit(true);
            self.close_settings();
            if let Some(next) = next {
                next(self);
            }
        } else {
            self.edit_changed();
        }
    }

    /// Sends `requests` to the player, or asks it for the state when there are none.
    pub(super) fn edit_send(&mut self, requests: Vec<EditRequest>) {
        let Some(editing) = &mut self.photo_edit.open else {
            return;
        };
        let (sent, schedule) = editing.queue.push(requests);
        editing.sent = sent;
        if schedule {
            let (queue, session) = (Arc::clone(&editing.queue), editing.session);
            let events = Arc::clone(&self.events);
            self.engine.run("photo editor", move |p| {
                requests::run(p, &queue, &events, session);
                Ok(())
            });
        }
    }

    /// Follows the panel after any change of it: what is painted, the histogram, the pointer over the picture.
    fn edit_changed(&mut self) {
        let Some(panel) = self.edit_panel() else {
            return;
        };
        let (page, wants) = (panel.page(), panel.wants_histogram());
        let on_picture = panel.tab() == Tab::Crop || panel.picking_gray();
        let Some(editing) = &mut self.photo_edit.open else {
            return;
        };
        if !still_leaving(page, editing.saving) {
            editing.next = None;
        }
        let had = std::mem::replace(&mut editing.wants_histogram, wants);
        let was_on_picture = std::mem::replace(&mut editing.on_picture, on_picture);
        if wants && !had {
            self.edit_ask_histogram();
        }
        if on_picture && !was_on_picture {
            self.edit_follow_picture();
        }
        if !on_picture && let Some(panel) = self.edit_panel_mut() {
            // Read again when it matters: with the crop tool the picture lies elsewhere.
            panel.set_picture(None, 1.0);
        }
        self.dirty_settings = true;
        self.sync_crop_frame();
        self.sync_edit_cursor();
    }

    /// Repaints the crop frame when it is not the one on screen.
    pub(super) fn sync_crop_frame(&mut self) {
        let shown = self.edit_panel().and_then(|panel| {
            let focused = panel.focus_visible && panel.focus() == PartId::CropFrame;
            Some((panel.crop_frame()?.rect(), focused))
        });
        let Some(editing) = &mut self.photo_edit.open else {
            return;
        };
        let framing = editing.hold == Some(Hold::Picture);
        let shown = shown.map(|(rect, focused)| (rect, focused, framing));
        if editing.crop_shown != shown {
            editing.crop_shown = shown;
            self.with_ui(|ui| {
                if let Some(edit) = ui.edit_mut() {
                    edit.framing = framing;
                    edit.crop_dirty.set(true);
                }
                Ok(())
            });
        }
    }

    fn edit_ask_histogram(&mut self) {
        let (player, events) = (self.engine.player(), Arc::clone(&self.events));
        let Some(editing) = &mut self.photo_edit.open else {
            return;
        };
        if editing.histogram.is_none()
            && let Some(player) = player
        {
            match histogram::Worker::start(player, events, editing.session) {
                Ok(worker) => editing.histogram = Some(worker),
                Err(e) => log::warn!("cannot start the histogram thread: {e}"),
            }
        }
        if let Some(worker) = &editing.histogram {
            worker.ask();
        }
    }

    fn on_edit_state(&mut self, session: Session, sent: u64, state: EditState) {
        if !self.is_session(session) {
            return;
        }
        let Some(editing) = &mut self.photo_edit.open else {
            return;
        };
        let wants = editing.wants_histogram;
        // The panel is ahead of an older state: the one after its last request is on its way.
        if editing.sent == sent {
            let ended = editing.save_end.take();
            if ended.is_some() {
                editing.saving = false;
            }
            self.edit_input(|panel| match ended {
                Some(error) => panel.save_finished(state, error.as_ref()),
                None => {
                    panel.set_state(state);
                    Vec::new()
                }
            });
        }
        if wants && self.editing() {
            self.edit_ask_histogram();
        }
        self.edit_follow_picture();
    }

    fn edit_save_ended(&mut self, error: Option<EditError>) {
        if let Some(editing) = &mut self.photo_edit.open {
            editing.save_end = Some(error);
            self.edit_send(Vec::new());
        }
    }

    fn on_edit_saved(&mut self, result: Result<Saved, EditError>) {
        match &result {
            Ok(saved) => self.osd(Osd::Message(saved_text(&text_of, &saved.path))),
            // The panel says it, when it is there.
            Err(error) if !self.editing() => self.osd(Osd::error(edit_message(error))),
            Err(_) => {}
        }
        self.edit_save_ended(result.err());
    }

    /// Takes the panel out of the compositor before that goes; [`App::restore_photo_edit`] puts it in the new one.
    pub(crate) fn park_photo_edit(&mut self) {
        let panel = self.ui.as_mut().and_then(|ui| ui.take_edit());
        if let Some(editing) = &mut self.photo_edit.open
            && panel.is_some()
        {
            editing.parked = panel;
            editing.crop_shown = None;
        }
    }

    /// Shows the parked panel in a new compositor. `false` when there is none.
    pub(crate) fn restore_photo_edit(&mut self) -> bool {
        let editing = self.photo_edit.open.as_mut();
        let Some(panel) = editing.and_then(|editing| editing.parked.take()) else {
            return false;
        };
        self.with_ui(|ui| {
            ui.open_edit(panel)?;
            ui.set_settings_t(1.0)
        });
        self.sync_crop_frame();
        true
    }
}

fn edit_message(error: &EditError) -> Osd {
    Osd::Message(text_of(error_id(error)).to_owned())
}
