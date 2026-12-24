//! Opening and closing the photo editor, what the player says about it, and what waits for it to close.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use lanterna_core::image::save::{EditError, Saved};
use lanterna_core::panels::photo_edit::{
    EditPanel, EditRequest, PartId, Tab, error_id, saved_text,
};
use lanterna_core::{CoreError, EditEnd, EditStart, EditState, MediaProfile};

use super::geometry::{profile_while_editing, still_leaving};
use super::{EditNews, EditUi, Editing, Next, Session, histogram, requests};
use crate::app::controller::{Controller, Raw};
use crate::app::state::{ACTIVE, Inner};
use crate::input::text_of;
use crate::panels::panel::Panel;
use crate::panels::settings::panel_texts;
use crate::theme;

/// The texts that are read aloud when they come or change: the user is not on them.
const SPOKEN: [PartId; 5] = [
    PartId::PageText,
    PartId::Losses,
    PartId::Message,
    PartId::Saving,
    PartId::PickGrayHint,
];

/// The words of what went wrong.
fn edit_message(error: &EditError) -> String {
    text_of(error_id(error)).to_owned()
}

impl Inner {
    /// The photo editor is open.
    pub(crate) fn editing(&self) -> bool {
        self.photo_edit.borrow().open.is_some()
    }

    /// What applies to the open file now.
    pub(crate) fn profile_now(&self) -> MediaProfile {
        let profile = self.s.borrow().profile;
        if self.editing() {
            profile_while_editing(profile)
        } else {
            profile
        }
    }

    /// Gives `f` the editor in the layer. `None` when the editor is not open.
    pub(super) fn with_edit<R>(&self, f: impl FnOnce(&mut EditUi) -> R) -> Option<R> {
        if !self.editing() {
            return None;
        }
        self.layer.with(|m| match &mut m.panel {
            Some(Panel::Edit(edit)) => Some(f(edit)),
            _ => None,
        })
    }

    /// Reads the editor of the layer. `None` when the editor is not open.
    pub(super) fn read_edit<R>(&self, f: impl FnOnce(&EditUi) -> R) -> Option<R> {
        if !self.editing() {
            return None;
        }
        self.layer.read(|m| match &m.panel {
            Some(Panel::Edit(edit)) => Some(f(edit)),
            _ => None,
        })
    }

    /// Opens the editor, or asks it to close.
    pub(crate) fn toggle_photo_edit(self: &Rc<Self>) {
        if !self.edit_input(EditPanel::request_close) {
            self.open_photo_edit();
        }
    }

    fn open_photo_edit(self: &Rc<Self>) {
        let ready = {
            let s = self.s.borrow();
            s.wanted && s.loading == 0 && s.profile.edit && !s.closing
        } && !crate::pip::is_pip()
            && !self.cast_active();
        if !ready || self.photo_edit.borrow().opening.is_some() {
            return;
        }
        let session = {
            let mut edit = self.photo_edit.borrow_mut();
            edit.last_session += 1;
            edit.opening = Some(edit.last_session);
            edit.last_session
        };
        let bridge = self.controller.bridge();
        self.controller
            .on_player("open the photo editor", move |p| {
                let begun = p.edit_begin().and_then(|start| {
                    // Another file was opened in between.
                    let state = p
                        .edit_state()
                        .ok_or(EditError::Failed(CoreError::Cancelled))?;
                    Ok((start, state))
                });
                bridge.push(Raw::Edit(EditNews::Begun(session, begun)));
            });
    }

    /// Forgets an editor that was asked for and is not open yet.
    pub(crate) fn cancel_photo_edit_opening(&self) {
        self.photo_edit.borrow_mut().opening = None;
    }

    pub(crate) fn on_edit_news(self: &Rc<Self>, news: &EditNews) {
        match news.clone() {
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
                if self.is_session(session) {
                    self.with_edit(|edit| edit.panel.set_histogram(histogram));
                    self.layer.queue_draw();
                }
            }
            EditNews::Picture(session, rect) => self.on_edit_picture(session, rect),
            EditNews::Ready(read) => {
                if let Err(error) = read {
                    let text = edit_message(&error);
                    self.osd_error(move || text.clone());
                }
                // The state says that the automatic values can be asked for.
                self.edit_send(Vec::new());
            }
            EditNews::Saved(result) => self.on_edit_saved(result),
            EditNews::Ended(end) => {
                self.leave_photo_edit_told(false);
                if end == EditEnd::FileChanged {
                    let text = edit_message(&EditError::Changed);
                    self.osd_warning(move || text.clone());
                }
            }
        }
    }

    /// Closes the editor without a question: its picture is no longer on screen.
    pub(crate) fn leave_photo_edit(self: &Rc<Self>) {
        self.leave_photo_edit_told(true);
    }

    fn leave_photo_edit_told(self: &Rc<Self>, tell: bool) {
        self.cancel_photo_edit_opening();
        if self.editing() {
            self.end_photo_edit(tell);
            self.close_edit_panel();
        }
    }

    /// Closes the side panel when it is the editor's.
    fn close_edit_panel(self: &Rc<Self>) {
        if self.layer.read(|m| matches!(m.panel, Some(Panel::Edit(_)))) {
            self.close_panel();
        }
    }

    pub(super) fn is_session(&self, session: Session) -> bool {
        let edit = self.photo_edit.borrow();
        edit.open.as_ref().is_some_and(|e| e.session == session)
    }

    fn on_edit_begun(
        self: &Rc<Self>,
        session: Session,
        begun: Result<(EditStart, EditState), EditError>,
    ) {
        let wanted = {
            let mut edit = self.photo_edit.borrow_mut();
            let wanted = edit.opening == Some(session);
            if wanted {
                edit.opening = None;
            }
            wanted
        };
        match begun {
            Err(error) if wanted => {
                log::info!("the photo editor did not open: {error}");
                let text = edit_message(&error);
                self.osd_warning(move || text.clone());
            }
            Ok((start, state)) if wanted && !crate::pip::is_pip() => {
                self.show_photo_edit(session, &start, state);
            }
            Ok(_) => self.controller.on_player("close the photo editor", |p| {
                if let Err(e) = p.edit_end() {
                    log::warn!("photo editor: {e}");
                }
            }),
            Err(_) => {}
        }
    }

    fn show_photo_edit(self: &Rc<Self>, session: Session, start: &EditStart, state: EditState) {
        self.photo_edit.borrow_mut().open = Some(Editing::new(session));
        self.end_image_pan();
        self.close_gear();
        let scale = self.edit_scale();
        let texts = panel_texts(&self.layer);
        self.show_panel(|height| {
            Panel::Edit(Box::new(EditUi {
                panel: EditPanel::new(start, state, height, texts),
                height,
                tip: None,
                framing: false,
                closed: false,
                scale,
            }))
        });
        self.edit_place_picture();
        self.sync_bar();
    }

    /// The editor is over: nothing of it is left but the panel that fades out. `tell` when the player does not know
    /// yet. Gives back what waited for it.
    pub(crate) fn end_photo_edit(self: &Rc<Self>, tell: bool) -> Option<Next> {
        if tell {
            self.edit_send(vec![EditRequest::Close]);
        }
        let editing = self.photo_edit.borrow_mut().open.take()?;
        for timer in [editing.follow_timer, editing.tip_timer, editing.keys_timer]
            .into_iter()
            .flatten()
        {
            timer.remove();
        }
        self.set_edit_cursor(None);
        self.layer.with(|m| {
            if let Some(Panel::Edit(edit)) = &mut m.panel {
                edit.closed = true;
                edit.tip = None;
                edit.framing = false;
            }
        });
        self.edit_place_picture();
        self.layer.queue_draw();
        self.sync_bar();
        editing.next
    }

    /// Runs `next` once the editor is closed, asking about changes that would be lost. `false` when the editor is not
    /// open: then `next` is dropped and the caller goes on. When the user stays in the editor `next` never runs.
    pub(crate) fn leave_editor_for(
        self: &Rc<Self>,
        next: impl FnOnce(&Rc<Inner>) + 'static,
    ) -> bool {
        let dropped = {
            let mut edit = self.photo_edit.borrow_mut();
            let Some(editing) = edit.open.as_mut() else {
                return false;
            };
            editing.next.replace(Box::new(next))
        };
        drop(dropped);
        // The question has to be seen.
        self.window.present();
        self.edit_input(EditPanel::request_close)
    }

    /// Gives the panel to `act` and does what it asks for. `false` when the editor is not open.
    pub(crate) fn edit_input(
        self: &Rc<Self>,
        act: impl FnOnce(&mut EditPanel) -> Vec<EditRequest>,
    ) -> bool {
        let before = self.edit_heard();
        let Some(requests) = self.with_edit(|edit| act(&mut edit.panel)) else {
            return false;
        };
        self.edit_run(requests);
        self.edit_say_changes(before);
        true
    }

    fn edit_run(self: &Rc<Self>, requests: Vec<EditRequest>) {
        let close = requests.contains(&EditRequest::Close);
        let requests: Vec<_> = requests
            .into_iter()
            .filter(|r| !matches!(r, EditRequest::Close | EditRequest::PickGray(_)))
            .collect();
        if let Some(editing) = self.photo_edit.borrow_mut().open.as_mut() {
            editing.saving |= requests.iter().any(|r| matches!(r, EditRequest::Save(_)));
        }
        if !requests.is_empty() {
            self.edit_send(requests);
        }
        if close {
            let next = self.end_photo_edit(true);
            self.close_edit_panel();
            if let Some(next) = next {
                next(self);
            }
        } else {
            self.edit_changed();
        }
    }

    /// Sends `requests` to the player, or asks it for the state when there are none.
    pub(super) fn edit_send(self: &Rc<Self>, requests: Vec<EditRequest>) {
        let (queue, session, schedule) = {
            let mut edit = self.photo_edit.borrow_mut();
            let Some(editing) = edit.open.as_mut() else {
                return;
            };
            let (sent, schedule) = editing.queue.push(requests);
            editing.sent = sent;
            (Arc::clone(&editing.queue), editing.session, schedule)
        };
        if schedule {
            let bridge = self.controller.bridge();
            self.controller.on_player("photo editor", move |p| {
                requests::run(p, &queue, &bridge, session);
            });
        }
    }

    /// Follows the panel after any change of it: what is painted, the histogram, the pointer over the picture.
    fn edit_changed(self: &Rc<Self>) {
        let Some((page, wants, on_picture)) = self.read_edit(|edit| {
            let panel = &edit.panel;
            (
                panel.page(),
                panel.wants_histogram(),
                panel.tab() == Tab::Crop || panel.picking_gray(),
            )
        }) else {
            return;
        };
        let (had, was_on_picture, forgotten) = {
            let mut edit = self.photo_edit.borrow_mut();
            let Some(editing) = edit.open.as_mut() else {
                return;
            };
            let forgotten = if still_leaving(page, editing.saving) {
                None
            } else {
                editing.next.take()
            };
            (
                std::mem::replace(&mut editing.wants_histogram, wants),
                std::mem::replace(&mut editing.on_picture, on_picture),
                forgotten,
            )
        };
        drop(forgotten);
        if wants && !had {
            self.edit_ask_histogram();
        }
        if on_picture && !was_on_picture {
            self.edit_follow_picture();
        }
        if !on_picture {
            // Read again when it matters: with the crop tool the picture lies elsewhere.
            self.with_edit(|edit| edit.panel.set_picture(None, 1.0));
        }
        self.sync_crop_frame();
        self.sync_edit_cursor();
        self.layer.queue_draw();
    }

    /// Shows the dragging state of the crop frame.
    pub(super) fn sync_crop_frame(&self) {
        let framing = self.edit_framing();
        self.with_edit(|edit| edit.framing = framing);
        self.layer.queue_draw();
    }

    fn edit_ask_histogram(&self) {
        let player = self.controller.player();
        let bridge = self.controller.bridge();
        let mut edit = self.photo_edit.borrow_mut();
        let Some(editing) = edit.open.as_mut() else {
            return;
        };
        if editing.histogram.is_none()
            && let Some(player) = player
        {
            match histogram::Worker::start(player, bridge, editing.session) {
                Ok(worker) => editing.histogram = Some(worker),
                Err(e) => log::warn!("cannot start the histogram thread: {e}"),
            }
        }
        if let Some(worker) = &editing.histogram {
            worker.ask();
        }
    }

    fn on_edit_state(self: &Rc<Self>, session: Session, sent: u64, state: EditState) {
        if !self.is_session(session) {
            return;
        }
        let (wants, current, ended) = {
            let mut edit = self.photo_edit.borrow_mut();
            let Some(editing) = edit.open.as_mut() else {
                return;
            };
            // The panel is ahead of an older state: the one after its last request is on its way.
            let current = editing.sent == sent;
            let ended = if current {
                let ended = editing.save_end.take();
                if ended.is_some() {
                    editing.saving = false;
                }
                ended
            } else {
                None
            };
            (editing.wants_histogram, current, ended)
        };
        if current {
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

    fn edit_save_ended(self: &Rc<Self>, error: Option<EditError>) {
        let open = {
            let mut edit = self.photo_edit.borrow_mut();
            edit.open
                .as_mut()
                .map(|editing| editing.save_end = Some(error))
        };
        if open.is_some() {
            self.edit_send(Vec::new());
        }
    }

    fn on_edit_saved(self: &Rc<Self>, result: Result<Saved, EditError>) {
        match &result {
            Ok(saved) => {
                let text = saved_text(&text_of, &saved.path);
                self.osd(move || text.clone(), theme::OSD_HOLD);
            }
            // The panel says it, when it is there.
            Err(error) if !self.editing() => {
                let text = edit_message(error);
                self.osd_error(move || text.clone());
            }
            Err(_) => {}
        }
        self.edit_save_ended(result.err());
    }

    /// The texts of the panel that a screen reader reads aloud, as they are now.
    fn edit_heard(&self) -> Option<Vec<(PartId, String)>> {
        if !self.screen_reader.runs() {
            return None;
        }
        self.read_edit(|edit| {
            edit.panel
                .parts()
                .into_iter()
                .filter(|part| SPOKEN.contains(&part.id))
                .map(|part| (part.id, part.name))
                .collect()
        })
    }

    /// Reads aloud the texts that came or changed since `before`.
    fn edit_say_changes(&self, before: Option<Vec<(PartId, String)>>) {
        let (Some(before), Some(after)) = (before, self.edit_heard()) else {
            return;
        };
        for text in to_say(&before, &after) {
            self.layer
                .announce(&text, crate::a11y::Priority::Medium.gtk());
        }
    }
}

/// The texts of `after` to read aloud: the ones that were not there before.
pub(super) fn to_say(before: &[(PartId, String)], after: &[(PartId, String)]) -> Vec<String> {
    after
        .iter()
        .filter(|(id, name)| {
            let was = before.iter().find(|(was, _)| was == id);
            was.is_none_or(|(_, was)| was != name)
        })
        .map(|(_, name)| name.clone())
        .collect()
}

impl Inner {
    /// Runs `act` now, or once the editor is closed when it is open (after the question about what would be lost).
    /// When the user stays in the editor `act` never runs.
    pub(crate) fn after_editor(self: &Rc<Self>, act: impl FnOnce(&Rc<Inner>) + 'static) {
        let waiting: Rc<std::cell::Cell<Option<Next>>> =
            Rc::new(std::cell::Cell::new(Some(Box::new(act))));
        let shared = Rc::clone(&waiting);
        let asked = self.leave_editor_for(move |i| {
            if let Some(act) = shared.take() {
                act(i);
            }
        });
        if !asked && let Some(act) = waiting.take() {
            act(self);
        }
    }

    /// Next or previous file asked from outside the window (the desktop's media keys): the editor closes first, and
    /// stays when there is no file to go to.
    fn step_from_desktop(self: &Rc<Self>, forward: bool) {
        if self.photo_edit.borrow().open.is_some() && !self.can_step_file(forward) {
            return;
        }
        self.after_editor(move |i| {
            if forward {
                i.controller.next_in_folder();
            } else {
                i.controller.previous_in_folder();
            }
        });
    }
}

/// The controls of the window, once there is one (main thread).
fn window_controls() -> Option<Rc<Inner>> {
    ACTIVE.with(|a| a.borrow().upgrade())
}

/// Opens files the desktop hands over (a second launch, a media player client). In the editor the question about what
/// would be lost comes first; when the user stays in it nothing opens.
pub(crate) fn open_from_desktop(controller: &Rc<Controller>, paths: Vec<PathBuf>) {
    match window_controls() {
        // A launch without a file only shows the window: the editor stays open.
        Some(inner) if !paths.is_empty() => {
            inner.after_editor(move |i| i.controller.open_paths(paths));
        }
        _ => controller.open_paths(paths),
    }
}

/// Steps to the next or previous file for the desktop, after the same question.
pub(crate) fn step_from_desktop(controller: &Rc<Controller>, forward: bool) {
    match window_controls() {
        Some(inner) => inner.step_from_desktop(forward),
        None if forward => controller.next_in_folder(),
        None => controller.previous_in_folder(),
    }
}
