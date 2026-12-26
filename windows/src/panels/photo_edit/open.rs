//! Opening and closing the photo editor, what the player says about it, and what waits for it to close.

use std::sync::Arc;

use lanterna_core::image::save::{Dropped, EditError, Saved};
use lanterna_core::panels::photo_edit::{
    EditAnswer, EditFlow, EditHold, EditPanel, EditRequest, EditTodo, PartId, SessionId,
    begin_edit, error_id, saved_text,
};
use lanterna_core::{EditEnd, EditStart, EditState, MediaProfile};
use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows::Win32::UI::WindowsAndMessaging::{IsIconic, KillTimer, SW_RESTORE, ShowWindow};

use super::{EditNews, Editing};
use crate::a11y::bridge::Heard;
use crate::app::{App, TIMER_EDIT_FOLLOW, TIMER_EDIT_KEYS, TIMER_EDIT_TIP};
use crate::controls::osd::Osd;
use crate::input::text_of;
use crate::panels::overlay::OverlayKind;
use crate::panels::settings::settings_panel::panel_texts;
use crate::video::engine::CoreEvent;
use crate::window::wndproc::set_edit_cursor;

impl App {
    /// The photo editor is open.
    pub(crate) fn editing(&self) -> bool {
        self.photo_edit.open.is_some()
    }

    /// What applies to the open file now.
    pub(crate) fn profile_now(&self) -> MediaProfile {
        if self.editing() {
            self.profile.while_editing()
        } else {
            self.profile
        }
    }

    pub(crate) fn edit_panel(&self) -> Option<&EditPanel> {
        let editing = self.photo_edit.open.as_ref()?;
        let shown = self.ui.as_ref().and_then(|ui| ui.edit_ref());
        shown.map(|edit| &edit.panel).or(editing.parked.as_ref())
    }

    /// The flow of the open editor beside its panel.
    pub(crate) fn edit_parts(&mut self) -> Option<(&mut EditFlow, &mut EditPanel)> {
        let editing = self.photo_edit.open.as_mut()?;
        let shown = self.ui.as_mut().and_then(|ui| ui.edit_mut());
        let panel = shown
            .map(|edit| &mut edit.panel)
            .or(editing.parked.as_mut())?;
        Some((&mut editing.flow, panel))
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
        if !ready {
            return;
        }
        let Some(session) = self.photo_edit.opening.ask() else {
            return;
        };
        let events = Arc::clone(&self.events);
        self.engine.run("open the photo editor", move |p| {
            events.push(CoreEvent::Edit(EditNews::Begun(session, begin_edit(p))));
            Ok(())
        });
    }

    /// Forgets an editor that was asked for and is not open yet.
    pub(crate) fn cancel_photo_edit_opening(&mut self) {
        self.photo_edit.opening.cancel();
    }

    pub(crate) fn on_edit_news(&mut self, news: EditNews) {
        match news {
            EditNews::Begun(session, begun) => self.on_edit_begun(session, begun),
            EditNews::Answer(session, answer) => self.on_edit_answer(session, answer),
            EditNews::Ready(read) => {
                if let Err(error) = read {
                    self.osd(Osd::error(edit_message(&error)));
                }
                // The state says that the automatic values can be asked for.
                self.edit_ask(EditFlow::ask_state);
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

    fn is_session(&self, session: SessionId) -> bool {
        let open = self.photo_edit.open.as_ref();
        open.is_some_and(|editing| editing.session == session)
    }

    fn on_edit_begun(
        &mut self,
        session: SessionId,
        begun: Result<(EditStart, EditState), EditError>,
    ) {
        let wanted = self.photo_edit.opening.answered(session);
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

    fn show_photo_edit(&mut self, session: SessionId, start: &EditStart, state: EditState) {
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
        self.edit_ask(|flow| flow.end(tell));
        let editing = self.photo_edit.open.take()?;
        // SAFETY: plain timer calls on our own window; releasing our own capture.
        unsafe {
            for timer in [TIMER_EDIT_KEYS, TIMER_EDIT_FOLLOW, TIMER_EDIT_TIP] {
                let _ = KillTimer(Some(self.hwnd), timer);
            }
            if editing.flow.hold().is_some() {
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
        self.edit_step(|flow, panel| flow.input(panel, act))
    }

    /// Like [`App::edit_input`], for what goes through the flow of the editor.
    pub(super) fn edit_step(
        &mut self,
        act: impl FnOnce(&mut EditFlow, &mut EditPanel) -> EditTodo,
    ) -> bool {
        let before = self.edit_heard();
        let Some((flow, panel)) = self.edit_parts() else {
            return false;
        };
        let todo = act(flow, panel);
        self.edit_apply(todo, before);
        true
    }

    /// Does what the editor asks of the app, and tells a screen reader what changed since `before`.
    pub(super) fn edit_apply(&mut self, todo: EditTodo, before: Option<Heard>) {
        if todo.requests {
            self.edit_run_queue();
        }
        if todo.closed {
            let next = self.end_photo_edit(true);
            self.close_settings();
            if let Some(next) = next {
                next(self);
            }
        } else {
            self.edit_changed(todo);
        }
        self.edit_say_changes(before);
    }

    /// For what changes nothing on screen and can only ask something of the player.
    fn edit_ask(&mut self, ask: impl FnOnce(&mut EditFlow) -> EditTodo) {
        let editing = self.photo_edit.open.as_mut();
        if editing.is_some_and(|editing| ask(&mut editing.flow).requests) {
            self.edit_run_queue();
        }
    }

    fn edit_run_queue(&self) {
        let Some(editing) = &self.photo_edit.open else {
            return;
        };
        let (queue, session) = (editing.flow.queue(), editing.session);
        let events = Arc::clone(&self.events);
        self.engine.run("photo editor", move |p| {
            queue.run(p, &|answer| {
                events.push(CoreEvent::Edit(EditNews::Answer(session, answer)));
            });
            Ok(())
        });
    }

    /// Follows the panel after any change of it: what is painted, the histogram, the pointer over the picture.
    fn edit_changed(&mut self, todo: EditTodo) {
        let Some((flow, panel)) = self.edit_parts() else {
            return;
        };
        let leaving = flow.leaving(panel);
        let Some(editing) = &mut self.photo_edit.open else {
            return;
        };
        if !leaving {
            editing.next = None;
        }
        if todo.histogram {
            self.edit_ask_histogram();
        }
        if todo.picture {
            self.edit_follow_picture();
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
        let framing = editing.flow.hold() == Some(EditHold::Picture);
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
        let Some(player) = self.engine.player() else {
            return;
        };
        let events = Arc::clone(&self.events);
        let Some(editing) = &mut self.photo_edit.open else {
            return;
        };
        let session = editing.session;
        editing.histogram.ask(&player, move |answer| {
            events.push(CoreEvent::Edit(EditNews::Answer(session, answer)));
        });
    }

    fn on_edit_answer(&mut self, session: SessionId, answer: EditAnswer) {
        if !self.is_session(session) {
            return;
        }
        // A histogram changes nothing but the graph.
        if matches!(answer, EditAnswer::Histogram(_)) {
            if let Some((flow, panel)) = self.edit_parts() {
                let _ = flow.hear(panel, answer);
                let shown = panel.wants_histogram();
                self.dirty_settings |= shown;
            }
            return;
        }
        self.edit_step(|flow, panel| flow.hear(panel, answer));
    }

    fn on_edit_saved(&mut self, result: Result<Saved, EditError>) {
        match &result {
            Ok(saved) => {
                let text = saved_text(&text_of, &saved.path, &saved.dropped);
                let message = Osd::Message(text);
                if saved.dropped.contains(&Dropped::Transparency) {
                    self.osd(Osd::warning(message));
                } else {
                    self.osd(message);
                }
            }
            // The panel says it, when it is there.
            Err(error) if !self.editing() => self.osd(Osd::error(edit_message(error))),
            Err(_) => {}
        }
        self.edit_ask(|flow| flow.save_ended(result.err()));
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
