//! The application's side of UI Automation: snapshots of the custom-drawn controls and the
//! operations clients may perform on them. The provider objects live in `a11y/uia.rs`.

mod about;
mod bar;
mod convert;
mod gear;
mod photo_edit;
mod playlist;
mod settings;
mod shortcuts;
mod transcript;

pub(crate) use self::convert::{block_code as convert_block_code, part_code as convert_code};
use self::gear::gear_elem_children;
use self::gear::gear_elem_parent;
pub(crate) use self::photo_edit::Heard;
use self::settings::settings_elem_children;
use self::settings::settings_elem_parent;

use lanterna_core::panels::photo_edit::PartId;
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};

use crate::a11y::events::{Change, Snapshot, changes, osd_notification, sync_baseline};
use crate::a11y::uia::{self, ElemId, Info, Role};
use crate::app::App;
use crate::draw::widgets::WidgetId;
use crate::input::Command;
use crate::panels::about::about_panel;
use crate::panels::gear::gear_panel;
use crate::panels::playlist::playlist_panel;
use crate::panels::settings::settings_panel::{Control, Part, Stop};
use crate::panels::shortcuts::shortcuts_panel;
use crate::platform::util::Rect;

thread_local! {
    /// The bar as it was when events were last raised for it (the UI thread only).
    static LAST_BAR: std::cell::RefCell<Vec<Snapshot>> = const { std::cell::RefCell::new(Vec::new()) };
}

impl App {
    /// Converts a rectangle in client pixels to a screen rectangle (left, top, width, height).
    fn screen_rect(&self, r: Rect) -> [f64; 4] {
        let mut p = POINT {
            x: r.x.round() as i32,
            y: r.y.round() as i32,
        };
        // SAFETY: valid point for the conversion.
        unsafe {
            let _ = ClientToScreen(self.hwnd, &mut p);
        }
        [
            f64::from(p.x),
            f64::from(p.y),
            f64::from(r.w),
            f64::from(r.h),
        ]
    }

    pub fn uia_children(&self, id: ElemId) -> Vec<ElemId> {
        match id {
            ElemId::Root => {
                // An overlay is modal: while it is open the controls behind it are not exposed.
                if self.overlay_hides_bar() {
                    return vec![if self.about_open {
                        ElemId::AboutPane
                    } else if self.shortcuts_open {
                        ElemId::ShortcutsPane
                    } else if self.playlist_open {
                        ElemId::PlaylistPane
                    } else if self.gear_open {
                        ElemId::GearPane
                    } else if self.convert_open {
                        ElemId::ConvertPane
                    } else {
                        ElemId::SettingsPane
                    }];
                }
                let mut out = if self.editing() {
                    self.edit_roots()
                } else {
                    Vec::new()
                };
                if self.has_media
                    && let Some(ui) = self.ui.as_ref()
                {
                    if self.win.is_compact() {
                        out.extend(ui.audio_label(false).map(|_| ElemId::AudioTitle));
                        out.extend(ui.audio_label(true).map(|_| ElemId::AudioDetails));
                    }
                    out.extend(ui.bar.a11y_order().into_iter().map(ElemId::Bar));
                }
                out.extend(self.transcript_roots());
                if self.orient_state().is_some() {
                    out.push(ElemId::Orient);
                }
                out.extend(self.prompt_ids().into_iter().map(ElemId::Bar));
                if self.empty_visible()
                    && let Some(ui) = &self.ui
                {
                    out.extend(
                        ui.empty_widgets
                            .iter()
                            .filter(|w| w.visible)
                            .map(|w| ElemId::Bar(w.id)),
                    );
                }
                out
            }
            ElemId::TranscriptPane | ElemId::TranscriptList => self.transcript_children(id),
            ElemId::AboutPane => {
                let Some(a) = self.about_ref() else {
                    return Vec::new();
                };
                let mut out = vec![ElemId::AboutClose, ElemId::AboutVersion];
                out.extend(a.has_licences.then_some(ElemId::AboutLicences));
                out.extend(a.has_notices.then_some(ElemId::AboutNotices));
                out.extend((0..a.item_count()).map(ElemId::AboutItem));
                out
            }
            ElemId::ShortcutsPane => {
                let Some(p) = self.shortcuts_ref() else {
                    return Vec::new();
                };
                std::iter::once(ElemId::ShortcutsClose)
                    .chain((0..p.items().len()).map(ElemId::ShortcutsItem))
                    .collect()
            }
            ElemId::PlaylistPane if self.playlist_open => {
                vec![ElemId::PlaylistClose, ElemId::PlaylistList]
            }
            ElemId::PlaylistList if self.playlist_open => {
                self.playlist_ref().map_or_else(Vec::new, |p| {
                    (0..p.names().len()).map(ElemId::PlaylistItem).collect()
                })
            }
            ElemId::EditPane => self.edit_children(),
            ElemId::ConvertPane | ElemId::ConvertList => self.convert_elem_children(id),
            ElemId::GearPane | ElemId::GearRow(_) if self.gear_open => self
                .gear_ref()
                .map_or_else(Vec::new, |g| gear_elem_children(g, id)),
            ElemId::SettingsPane | ElemId::SettingRow(_) => self
                .ui
                .as_ref()
                .and_then(|u| u.settings.as_ref())
                .map_or_else(Vec::new, |s| settings_elem_children(&s.model, id)),
            _ => Vec::new(),
        }
    }

    /// What a screen reader can observe about every exposed element, for detecting what a
    /// language change renamed.
    pub fn uia_names(&mut self) -> Vec<Snapshot> {
        let mut out = Vec::new();
        let mut pending = vec![ElemId::Root];
        while let Some(id) = pending.pop() {
            if let Some(info) = self.uia_info(id) {
                out.push(Snapshot::of(id, &info));
            }
            pending.extend(self.uia_children(id));
        }
        out
    }

    /// Raises the property changes between the `before` snapshot and the elements now.
    pub fn uia_announce_renames(&mut self, before: &[Snapshot]) {
        let after = self.uia_names();
        self.uia_raise(&changes(before, &after));
    }

    /// Raises the events for what changed in the bar since the last call, so a screen reader
    /// hears slider values, button names and states that change while it is not looking.
    /// Keeps a lightweight baseline even when no client is listening; events are raised only while
    /// a client is subscribed.
    pub(crate) fn uia_sync_bar_events(&mut self) {
        if self.overlay_hides_bar() {
            LAST_BAR.with_borrow_mut(Vec::clear);
            return;
        }
        let now = self.bar_snapshots();
        let listening = uia::clients_are_listening();
        let (structure_changed, events) =
            LAST_BAR.with_borrow_mut(|last| sync_baseline(last, now, listening));
        if structure_changed {
            uia::raise_root_structure_changed(self.hwnd);
        }
        self.uia_raise(&events);
    }

    /// Forgets the recorded bar state, so the next sync raises nothing (the caller raises the
    /// differences itself).
    pub(crate) fn uia_forget_bar_events(&mut self) {
        LAST_BAR.with_borrow_mut(Vec::clear);
    }

    pub(crate) fn uia_raise(&self, events: &[Change]) {
        for event in events {
            match event {
                Change::Name { id, old, new } => uia::raise_name_changed(self.hwnd, *id, old, new),
                Change::Value { id, old, new } => {
                    uia::raise_value_changed(self.hwnd, *id, *old, *new);
                }
                Change::TextValue { id, old, new } => {
                    uia::raise_text_value_changed(self.hwnd, *id, old.as_deref(), new.as_deref());
                }
                Change::Selected { id, old, new } => {
                    uia::raise_selected_changed(self.hwnd, *id, *old, *new);
                }
                Change::Expanded { id, old, new } => {
                    uia::raise_expanded_changed(self.hwnd, *id, *old, *new);
                }
                Change::Toggle { id, old, new } => {
                    uia::raise_toggle_changed(self.hwnd, *id, *old, *new);
                }
                Change::Enabled { id, old, new } => {
                    uia::raise_enabled_changed(self.hwnd, *id, *old, *new);
                }
                Change::Offscreen { id, old, new } => {
                    uia::raise_offscreen_changed(self.hwnd, *id, *old, *new);
                }
            }
        }
    }

    /// Sends an on-screen message to the screen reader's live region.
    pub(crate) fn uia_announce(&self, text: &str) {
        if uia::clients_are_listening()
            && let Some(n) = osd_notification(text)
        {
            uia::raise_notification(self.hwnd, &n);
        }
    }

    pub fn uia_parent(&self, id: ElemId) -> Option<ElemId> {
        match id {
            ElemId::Root => None,
            ElemId::TranscriptList | ElemId::TranscriptMessage | ElemId::TranscriptButton(_) => {
                Some(ElemId::TranscriptPane)
            }
            ElemId::TranscriptLine(_) => Some(ElemId::TranscriptList),
            ElemId::SettingsClose => Some(ElemId::SettingsPane),
            ElemId::SettingRow(_) | ElemId::SettingSegment(_, _) => self
                .ui
                .as_ref()
                .and_then(|u| u.settings.as_ref())
                .and_then(|s| settings_elem_parent(&s.model, id)),
            ElemId::AboutClose
            | ElemId::AboutVersion
            | ElemId::AboutLicences
            | ElemId::AboutNotices
            | ElemId::AboutItem(_) => Some(ElemId::AboutPane),
            ElemId::ShortcutsClose | ElemId::ShortcutsItem(_) => Some(ElemId::ShortcutsPane),
            ElemId::PlaylistClose | ElemId::PlaylistList => Some(ElemId::PlaylistPane),
            ElemId::PlaylistItem(_) => Some(ElemId::PlaylistList),
            ElemId::GearBack(_) | ElemId::GearRow(_) if self.gear_open => {
                self.gear_ref().and_then(|g| gear_elem_parent(g, id))
            }
            ElemId::GearBack(_) | ElemId::GearRow(_) => None,
            ElemId::EditPart(PartId::CropFrame) => Some(ElemId::Root),
            ElemId::EditPart(_) => Some(ElemId::EditPane),
            ElemId::ConvertPart(crate::panels::convert::Part::Failure(_)) => {
                Some(ElemId::ConvertList)
            }
            ElemId::ConvertPart(_) | ElemId::ConvertBlock(_) | ElemId::ConvertList => {
                Some(ElemId::ConvertPane)
            }
            ElemId::Bar(_)
            | ElemId::Orient
            | ElemId::AudioTitle
            | ElemId::AudioDetails
            | ElemId::TranscriptPane
            | ElemId::SettingsPane
            | ElemId::AboutPane
            | ElemId::PlaylistPane
            | ElemId::GearPane
            | ElemId::EditPane
            | ElemId::ConvertPane
            | ElemId::ShortcutsPane => Some(ElemId::Root),
        }
    }

    pub fn uia_info(&mut self, id: ElemId) -> Option<Info> {
        match id {
            ElemId::Root => None,
            ElemId::Bar(w) => self.bar_info(w),
            ElemId::Orient => self.orient_info(),
            ElemId::AudioTitle | ElemId::AudioDetails => {
                let details = id == ElemId::AudioDetails;
                let (text, r) = self.ui.as_ref()?.audio_label(details)?;
                let mut info = Info::new(
                    text,
                    Role::Text,
                    if details {
                        "AudioDetails"
                    } else {
                        "AudioTitle"
                    },
                );
                info.rect = self.screen_rect(r);
                Some(info)
            }
            ElemId::EditPane | ElemId::EditPart(_) => self.edit_info(id),
            ElemId::TranscriptPane
            | ElemId::TranscriptList
            | ElemId::TranscriptMessage
            | ElemId::TranscriptButton(_)
            | ElemId::TranscriptLine(_)
                if !self.overlay_hides_bar() =>
            {
                self.transcript_info(id)
            }
            _ if self.settings_open && self.about_open => self.about_info(id),
            _ if self.settings_open && self.shortcuts_open => self.shortcuts_info(id),
            _ if self.settings_open && self.playlist_open => self.playlist_info(id),
            _ if self.settings_open && self.gear_open => self.gear_info(id),
            _ if self.settings_open && self.convert_open => self.convert_info(id),
            _ if self.settings_open => self.settings_info(id),
            _ => None,
        }
    }

    /// Element under a screen point.
    pub fn uia_hit(&mut self, x: f64, y: f64) -> Option<ElemId> {
        let mut p = POINT {
            x: x.round() as i32,
            y: y.round() as i32,
        };
        // SAFETY: valid point for the conversion.
        unsafe {
            let _ = ScreenToClient(self.hwnd, &mut p);
        }
        if let Some(id) = self.edit_elem_at(p.x, p.y) {
            return Some(id);
        }
        if self.settings_open
            && self.about_open
            && let Some(hit) = self.ui.as_ref().and_then(|u| u.about_hit(p.x, p.y))
        {
            return Some(match hit {
                Some(about_panel::Part::Close) => ElemId::AboutClose,
                Some(about_panel::Part::Licences) => ElemId::AboutLicences,
                Some(about_panel::Part::Notices) => ElemId::AboutNotices,
                None => self.about_item_at(p.x, p.y).unwrap_or(ElemId::AboutPane),
            });
        }
        if self.settings_open
            && self.shortcuts_open
            && let Some(hit) = self.ui.as_ref().and_then(|u| u.shortcuts_hit(p.x, p.y))
        {
            return Some(match hit {
                Some(shortcuts_panel::Part::Close) => ElemId::ShortcutsClose,
                None => self
                    .shortcuts_item_at(p.x, p.y)
                    .unwrap_or(ElemId::ShortcutsPane),
            });
        }
        if self.settings_open
            && self.playlist_open
            && let Some(hit) = self.ui.as_ref().and_then(|u| u.playlist_hit(p.x, p.y))
        {
            return Some(match hit {
                Some(playlist_panel::Part::Close) => ElemId::PlaylistClose,
                Some(playlist_panel::Part::File(index)) => ElemId::PlaylistItem(index),
                None => ElemId::PlaylistPane,
            });
        }
        if self.settings_open
            && self.gear_open
            && let Some(hit) = self.ui.as_ref().and_then(|u| u.gear_hit(p.x, p.y))
        {
            return hit
                .and_then(|part| gear::gear_part_id(self.gear_ref()?, part))
                .or(Some(ElemId::GearPane));
        }
        if self.convert_open
            && let Some(id) = self.convert_elem_at(p.x, p.y)
        {
            return Some(id);
        }
        if self.settings_open
            && !self.about_open
            && !self.convert_open
            && !self.shortcuts_open
            && !self.playlist_open
            && !self.gear_open
            && !self.editing()
            && let Some(hit) = self.ui.as_ref().and_then(|u| u.settings_hit(p.x, p.y))
        {
            return Some(match hit {
                Some(Part::Close) => ElemId::SettingsClose,
                Some(Part::Segment(i, j)) => self
                    .ui
                    .as_ref()
                    .and_then(|u| u.settings.as_ref())
                    .and_then(|s| s.model.rows().get(i))
                    .and_then(|r| {
                        u8::try_from(j)
                            .ok()
                            .map(|j| ElemId::SettingSegment(r.id, j))
                    })
                    .unwrap_or(ElemId::SettingsPane),
                Some(Part::Previous(i) | Part::Next(i) | Part::Toggle(i)) => self
                    .ui
                    .as_ref()
                    .and_then(|u| u.settings.as_ref())
                    .and_then(|s| s.model.rows().get(i))
                    .map_or(ElemId::SettingsPane, |r| ElemId::SettingRow(r.id)),
                None => ElemId::SettingsPane,
            });
        }
        if self.overlay_hides_bar() {
            return None;
        }
        if self.orient_hit(p.x, p.y) {
            return Some(ElemId::Orient);
        }
        if self.win.is_compact()
            && let Some(ui) = &self.ui
        {
            for (details, id) in [(false, ElemId::AudioTitle), (true, ElemId::AudioDetails)] {
                if ui
                    .audio_label(details)
                    .is_some_and(|(_, r)| r.contains(p.x as f32, p.y as f32))
                {
                    return Some(id);
                }
            }
        }
        self.hit(p.x, p.y)
            .map(ElemId::Bar)
            .or_else(|| self.transcript_elem_at(p.x, p.y))
    }

    pub fn uia_focus(&mut self) -> Option<ElemId> {
        if self.settings_open && self.about_open {
            return self.about_ref().map(|a| match a.focus {
                about_panel::Part::Close => ElemId::AboutClose,
                about_panel::Part::Licences => ElemId::AboutLicences,
                about_panel::Part::Notices => ElemId::AboutNotices,
            });
        }
        if self.settings_open && self.shortcuts_open {
            return Some(ElemId::ShortcutsClose);
        }
        if self.settings_open && self.playlist_open {
            return self.playlist_ref().map(|p| match p.focus {
                playlist_panel::Part::Close => ElemId::PlaylistClose,
                playlist_panel::Part::File(index) => ElemId::PlaylistItem(index),
            });
        }
        if self.settings_open && self.gear_open {
            let g = self.gear_ref()?;
            let part = match g.focus {
                gear_panel::Stop::Back => gear_panel::Part::Back,
                gear_panel::Stop::Item(index) => gear_panel::Part::Item(index),
            };
            return gear::gear_part_id(g, part);
        }
        if self.settings_open && self.convert_open {
            return self.convert_panel().map(|p| ElemId::ConvertPart(p.focus));
        }
        if self.editing() && self.focus.is_none() {
            return self.edit_panel().map(|p| ElemId::EditPart(p.focus()));
        }
        if self.overlay_hides_bar() {
            return self
                .ui
                .as_ref()
                .and_then(|u| u.settings.as_ref())
                .and_then(|s| match s.model.focus {
                    Stop::Close => Some(ElemId::SettingsClose),
                    Stop::Row(i) => s.model.rows().get(i).map(|r| ElemId::SettingRow(r.id)),
                });
        }
        if self.transcript_has_keys()
            && let Some(view) = self.ui.as_ref().and_then(|u| u.transcript.as_ref())
        {
            return Some(ElemId::of_part(view.model.focus));
        }
        self.focus.map(ElemId::Bar)
    }

    /// Tells assistive technology where the keyboard focus went.
    pub(crate) fn notify_focus_changed(&mut self) {
        if let Some(id) = self.uia_focus() {
            uia::raise_focus_changed(self.hwnd, id);
        }
    }

    pub fn uia_invoke(&mut self, id: ElemId) -> bool {
        let done = match id {
            ElemId::Bar(w) => {
                let usable = self.bar_info(w).is_some_and(|i| i.invoke && i.enabled);
                if usable {
                    self.activate(w);
                }
                usable
            }
            ElemId::Orient => {
                let usable = !self.settings_open && self.orient_state().is_some();
                if usable {
                    self.reset_view();
                }
                usable
            }
            ElemId::SettingsClose => self.settings_click(Part::Close),
            ElemId::SettingRow(row_id) => {
                let Some(i) = self.settings_row_index(row_id) else {
                    return false;
                };
                let invokable = self
                    .settings_model()
                    .and_then(|m| m.rows().get(i))
                    .is_some_and(|r| {
                        matches!(r.control, Control::Stepper { .. } | Control::Action { .. })
                    });
                invokable && self.settings_click(Part::Next(i))
            }
            ElemId::EditPart(part) => {
                self.edit_info(id).is_some_and(|i| i.invoke) && self.edit_press(part)
            }
            ElemId::TranscriptButton(part) => self.uia_invoke_transcript(part),
            ElemId::TranscriptLine(index) => {
                self.uia_invoke_transcript(lanterna_core::panels::transcript::Part::Line(index))
            }
            ElemId::AboutClose => self.about_click(about_panel::Part::Close),
            ElemId::AboutLicences => self.about_click(about_panel::Part::Licences),
            ElemId::AboutNotices => self.about_click(about_panel::Part::Notices),
            ElemId::ShortcutsClose => self.shortcuts_click(shortcuts_panel::Part::Close),
            ElemId::PlaylistClose => self.playlist_activate(playlist_panel::Part::Close),
            ElemId::PlaylistItem(index) => {
                self.playlist_activate(playlist_panel::Part::File(index))
            }
            ElemId::GearBack(_) | ElemId::GearRow(_) => self.uia_invoke_gear(id),
            ElemId::ConvertPart(part) => {
                self.convert_info(id).is_some_and(|i| i.invoke) && self.convert_press(part)
            }
            _ => false,
        };
        self.flush();
        done
    }

    pub fn uia_toggle(&mut self, id: ElemId) -> bool {
        let done = match id {
            ElemId::Bar(WidgetId::Transcript) => {
                let usable = self
                    .bar_info(WidgetId::Transcript)
                    .is_some_and(|i| i.enabled);
                if usable {
                    self.toggle_audio_panel();
                }
                usable
            }
            ElemId::TranscriptButton(part) => {
                self.transcript_info(id).is_some_and(|i| i.toggle.is_some())
                    && self.uia_invoke_transcript(part)
            }
            ElemId::Bar(WidgetId::Subtitles) => {
                let usable = self
                    .bar_info(WidgetId::Subtitles)
                    .is_some_and(|i| i.enabled);
                if usable {
                    self.toggle_subtitles();
                }
                usable
            }
            ElemId::Bar(WidgetId::Slideshow) => {
                let usable = self
                    .bar_info(WidgetId::Slideshow)
                    .is_some_and(|i| i.enabled);
                if usable {
                    self.toggle_slideshow();
                }
                usable
            }
            ElemId::Bar(WidgetId::Motion) => {
                let usable = self.bar_info(WidgetId::Motion).is_some_and(|i| i.enabled);
                if usable {
                    self.execute(Command::ToggleMotion);
                }
                usable
            }
            ElemId::Bar(WidgetId::Info) => {
                let usable = self.bar_info(WidgetId::Info).is_some_and(|i| i.enabled);
                if usable {
                    self.execute(Command::ShowImageInfo);
                }
                usable
            }
            ElemId::Bar(WidgetId::Edit) => {
                let usable = self.bar_info(WidgetId::Edit).is_some_and(|i| i.enabled);
                if usable {
                    self.execute(Command::EditPicture);
                }
                usable
            }
            ElemId::Bar(WidgetId::Turntable) => {
                let usable = self
                    .bar_info(WidgetId::Turntable)
                    .is_some_and(|i| i.enabled);
                if usable {
                    self.execute(Command::ToggleTurntable);
                }
                usable
            }
            ElemId::Bar(WidgetId::Wireframe) => {
                let usable = self
                    .bar_info(WidgetId::Wireframe)
                    .is_some_and(|i| i.enabled);
                if usable {
                    self.execute(Command::ToggleWireframe);
                }
                usable
            }
            ElemId::EditPart(part) => {
                self.edit_info(id).is_some_and(|i| i.toggle.is_some()) && self.edit_press(part)
            }
            // A layer of a model in the gear: the same as pressing its row.
            ElemId::GearRow(_) if self.gear_open => self.uia_invoke_gear(id),
            ElemId::SettingRow(row_id) => {
                let Some(i) = self.settings_row_index(row_id) else {
                    return false;
                };
                let toggleable = self
                    .settings_model()
                    .and_then(|m| m.rows().get(i))
                    .is_some_and(|r| matches!(r.control, Control::Switch { .. }));
                toggleable && self.settings_click(Part::Toggle(i))
            }
            _ => false,
        };
        self.flush();
        done
    }

    pub fn uia_select(&mut self, id: ElemId) -> bool {
        let done = match id {
            ElemId::EditPart(part) => {
                self.edit_info(id).is_some_and(|i| i.selected.is_some()) && self.edit_press(part)
            }
            ElemId::SettingSegment(row_id, j) => self
                .settings_row_index(row_id)
                .is_some_and(|i| self.settings_click(Part::Segment(i, usize::from(j)))),
            ElemId::PlaylistItem(index) => {
                self.playlist_activate(playlist_panel::Part::File(index))
            }
            ElemId::TranscriptLine(index) => {
                self.uia_invoke_transcript(lanterna_core::panels::transcript::Part::Line(index))
            }
            ElemId::GearRow(_) => {
                self.gear_info(id).is_some_and(|i| i.selected.is_some()) && self.uia_invoke_gear(id)
            }
            ElemId::ConvertPart(part) => {
                self.convert_info(id).is_some_and(|i| i.selected.is_some())
                    && self.convert_press(part)
            }
            _ => false,
        };
        self.flush();
        done
    }

    fn can_focus_bar_widget(&self, widget_id: WidgetId) -> bool {
        self.ui.as_ref().is_some_and(|ui| {
            if widget_id.is_empty_state() {
                self.empty_visible()
                    && ui
                        .empty_widgets
                        .iter()
                        .any(|w| w.id == widget_id && w.is_interactive())
            } else if widget_id.is_prompt() {
                ui.prompts
                    .widget(widget_id)
                    .is_some_and(crate::draw::widgets::Widget::is_interactive)
            } else {
                self.has_media
                    && ui
                        .bar
                        .widget(widget_id)
                        .is_some_and(crate::draw::widgets::Widget::is_interactive)
            }
        })
    }

    pub fn uia_focus_bar(&mut self, widget_id: WidgetId) -> bool {
        if self.settings_open || !self.can_focus_bar_widget(widget_id) {
            return false;
        }
        if !widget_id.is_empty_state() && !widget_id.is_prompt() {
            self.activity();
            if self.settings_open || !self.is_widget_activatable(widget_id) {
                self.flush();
                return false;
            }
        }
        self.set_focus(Some(widget_id));
        self.flush();
        true
    }

    pub fn uia_focus_playlist(&mut self, id: ElemId) -> bool {
        if !self.playlist_open {
            return false;
        }
        let part = match id {
            ElemId::PlaylistClose => playlist_panel::Part::Close,
            ElemId::PlaylistItem(index) => playlist_panel::Part::File(index),
            _ => return false,
        };
        let done = self.playlist_model().is_some_and(|p| p.focus_part(part));
        if done {
            self.dirty_settings = true;
            self.flush();
            self.notify_focus_changed();
        }
        done
    }

    pub fn uia_set_range(&mut self, id: ElemId, value: f64) -> bool {
        // A client may send NaN or infinity; neither is a position or a volume.
        if !value.is_finite() || self.overlay_hides_bar() {
            return false;
        }
        let done = match id {
            ElemId::EditPart(part) => {
                self.edit_info(id).is_some_and(|i| i.range.is_some())
                    && self.edit_set_value(part, value)
            }
            ElemId::Bar(WidgetId::Seek) => {
                self.seek_to(value, lanterna_core::SeekPrecision::Default)
            }
            ElemId::Bar(WidgetId::Volume) if !self.passthrough_active() => {
                // Like the slider: a volume the user sets by hand also ends the mute.
                self.set_volume(value, true);
                true
            }
            _ => false,
        };
        self.flush();
        done
    }
}

#[cfg(test)]
mod tests;
