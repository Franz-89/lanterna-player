//! The application's side of UI Automation: snapshots of the custom-drawn controls and the
//! operations clients may perform on them. The provider objects live in `uia.rs`.

use std::time::Instant;

use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};

use super::App;
use crate::strings;
use crate::theme;
use crate::uia::{self, ElemId, Info, Range, Role};
use crate::ui::about_panel;
use crate::ui::playlist_panel;
use crate::ui::settings_panel::{Control, Outcome, Part, RowId, SettingsPanel, Stop};
use crate::ui::shortcuts_panel;
use crate::ui::widgets::{Kind, Widget, WidgetId};
use crate::util::Rect;

impl App {
    /// Converts a rectangle in client pixels to a screen rectangle (left, top, width, height).
    fn screen_rect(&self, r: Rect) -> [f64; 4] {
        let mut p = POINT { x: r.x.round() as i32, y: r.y.round() as i32 };
        // SAFETY: valid point for the conversion.
        unsafe {
            let _ = ClientToScreen(self.hwnd, &mut p);
        }
        [f64::from(p.x), f64::from(p.y), f64::from(r.w), f64::from(r.h)]
    }

    pub fn uia_children(&self, id: ElemId) -> Vec<ElemId> {
        match id {
            ElemId::Root => {
                let mut out = Vec::new();
                if self.has_media
                    && let Some(ui) = self.ui.as_ref()
                {
                    if self.win.audio {
                        out.extend(ui.audio_label(false).map(|_| ElemId::AudioTitle));
                        out.extend(ui.audio_label(true).map(|_| ElemId::AudioDetails));
                    }
                    out.extend(ui.bar.widgets.iter().filter(|w| w.visible).map(|w| ElemId::Bar(w.id)));
                }
                if self.orient_state().is_some() {
                    out.push(ElemId::Orient);
                }
                if self.empty_visible() && let Some(ui) = &self.ui {
                    out.extend(ui.empty_widgets.iter().filter(|w| w.visible).map(|w| ElemId::Bar(w.id)));
                }
                if self.settings_open {
                    out.push(if self.about_open {
                        ElemId::AboutPane
                    } else if self.shortcuts_open {
                        ElemId::ShortcutsPane
                    } else if self.playlist_open {
                        ElemId::PlaylistPane
                    } else {
                        ElemId::SettingsPane
                    });
                }
                out
            }
            ElemId::AboutPane => {
                let Some(a) = self.about_ref() else { return Vec::new() };
                let mut out = vec![ElemId::AboutClose, ElemId::AboutVersion];
                out.extend(a.has_licences.then_some(ElemId::AboutLicences));
                out.extend(a.has_notices.then_some(ElemId::AboutNotices));
                out.extend((0..a.item_texts().len()).map(ElemId::AboutItem));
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
            ElemId::PlaylistPane if self.playlist_open => vec![ElemId::PlaylistClose, ElemId::PlaylistList],
            ElemId::PlaylistList if self.playlist_open => self.playlist_ref().map_or_else(Vec::new, |p| {
                (0..p.names().len()).map(ElemId::PlaylistItem).collect()
            }),
            ElemId::SettingsPane | ElemId::SettingRow(_) => self
                .ui
                .as_ref()
                .and_then(|u| u.settings.as_ref())
                .map_or_else(Vec::new, |s| settings_elem_children(&s.model, id)),
            _ => Vec::new(),
        }
    }

    /// Names of every exposed element, for detecting what a language change renamed.
    pub fn uia_names(&mut self) -> Vec<(ElemId, String)> {
        let mut out = Vec::new();
        let mut pending = vec![ElemId::Root];
        while let Some(id) = pending.pop() {
            if let Some(info) = self.uia_info(id) {
                out.push((id, info.name));
            }
            pending.extend(self.uia_children(id));
        }
        out
    }

    /// Raises a name change for each element whose name differs from the `before` snapshot.
    pub fn uia_announce_renames(&mut self, before: &[(ElemId, String)]) {
        for (id, name) in self.uia_names() {
            if let Some((_, old)) = before.iter().find(|(b, _)| *b == id)
                && *old != name
            {
                uia::raise_name_changed(self.hwnd, id, old, &name);
            }
        }
    }

    pub fn uia_parent(&self, id: ElemId) -> Option<ElemId> {
        match id {
            ElemId::Root => None,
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
            ElemId::Bar(_)
            | ElemId::Orient
            | ElemId::AudioTitle
            | ElemId::AudioDetails
            | ElemId::SettingsPane
            | ElemId::AboutPane
            | ElemId::PlaylistPane
            | ElemId::ShortcutsPane => Some(ElemId::Root),
        }
    }

    fn bar_widget_rect_px(&self, w: &Widget) -> Rect {
        let Some(ui) = self.ui.as_ref() else { return w.rect };
        let s = self.scale;
        let bar = if w.id.is_empty_state() { ui.empty_rect_px() } else { ui.bar_rect_px() };
        Rect::new(bar.x + w.rect.x * s, bar.y + w.rect.y * s, w.rect.w * s, w.rect.h * s)
    }

    fn bar_name(&self, w: &Widget) -> String {
        match w.id {
            WidgetId::PlayPause => if self.st.paused { strings::acc_play() } else { strings::acc_pause() }.to_string(),
            WidgetId::Previous => strings::acc_previous().to_string(),
            WidgetId::Next => strings::acc_next().to_string(),
            WidgetId::Elapsed | WidgetId::Total => {
                let text = match &w.kind {
                    Kind::Label { text, .. } => text.as_str(),
                    _ => "",
                };
                let label = if w.id == WidgetId::Elapsed { strings::acc_elapsed() } else { strings::acc_total() };
                strings::accessibility_time(label, text)
            }
            WidgetId::Seek => strings::acc_seek().to_string(),
            WidgetId::Mute => if self.st.muted { strings::acc_unmute() } else { strings::acc_mute() }.to_string(),
            WidgetId::Volume => strings::acc_volume().to_string(),
            WidgetId::Subtitles => strings::acc_subtitles().to_string(),
            WidgetId::Cast => strings::text(strings::Key::AccCast).to_string(),
            WidgetId::Fullscreen => if self.win.fullscreen { strings::acc_windowed() } else { strings::acc_fullscreen() }.to_string(),
            WidgetId::OpenFile => strings::open_file().to_string(),
            WidgetId::Recent(_) => match &w.kind {
                Kind::Label { text, .. } => text.clone(),
                _ => String::new(),
            },
            WidgetId::Restore => strings::pip_restore().to_string(),
            WidgetId::Close => strings::pip_close().to_string(),
        }
    }

    fn bar_info(&self, id: WidgetId) -> Option<Info> {
        let ui = self.ui.as_ref()?;
        let w = if id.is_empty_state() {
            if !self.empty_visible() {
                return None;
            }
            ui.empty_widgets.iter().find(|w| w.id == id)?
        } else {
            ui.bar.widget(id)?
        };
        if !w.visible {
            return None;
        }
        let role = match &w.kind {
            Kind::Slider(_) => Role::Slider,
            Kind::Label { .. } if !w.clickable => Role::Text,
            _ => Role::Button,
        };
        let mut info = Info::new(self.bar_name(w), role, format!("{id:?}"));
        info.rect = self.screen_rect(self.bar_widget_rect_px(w));
        info.enabled = w.enabled;
        info.focusable = w.is_interactive();
        info.focused = self.focus == Some(id);
        info.offscreen = !id.is_empty_state() && !self.controls_visible;
        info.invoke = role == Role::Button;
        info.range = match id {
            WidgetId::Seek => Some(Range {
                value: self.scrub.unwrap_or(self.st.position).clamp(0.0, self.st.duration.max(0.0)),
                min: 0.0,
                max: self.st.duration.max(0.0),
                small: f64::from(self.settings.seek_step_secs),
                large: 60.0,
            }),
            WidgetId::Volume => Some(Range {
                value: if self.st.muted { 0.0 } else { self.st.volume.clamp(0.0, 100.0) },
                min: 0.0,
                max: 100.0,
                small: f64::from(self.settings.volume_step),
                large: 10.0,
            }),
            _ => None,
        };
        Some(info)
    }

    /// The orient: a button that resets the view, with the heading as its value.
    fn orient_info(&self) -> Option<Info> {
        let (heading, fov) = self.orient_state()?;
        let r = self.orient_rect_px()?;
        let mut info = Info::new(strings::reset_view(), Role::Button, "Orient");
        info.rect = self.screen_rect(r);
        info.offscreen = !self.controls_visible;
        info.invoke = true;
        info.value = Some(strings::heading(heading));
        info.help = Some(strings::compass_help(heading, fov));
        Some(info)
    }

    fn settings_info(&mut self, id: ElemId) -> Option<Info> {
        let (mut info, rect_px) = {
            let ui = self.ui.as_ref()?;
            let panel = &ui.settings.as_ref()?.model;
            let (info, local_rect) = settings_elem_info(panel, id)?;
            let origin = ui.settings_rect_px();
            let k = self.scale;
            let rect_px = match local_rect {
                Some(r) => Rect::new(origin.x + r.x * k, origin.y + r.y * k, r.w * k, r.h * k),
                None => origin,
            };
            (info, rect_px)
        };
        info.rect = self.screen_rect(rect_px);
        Some(info)
    }

    /// The list entry under a client-pixel point of the About panel.
    fn about_item_at(&self, x: i32, y: i32) -> Option<ElemId> {
        let a = self.about_ref()?;
        let r = self.ui.as_ref()?.settings_rect_px();
        let (lx, ly) = ((x as f32 - r.x) / self.scale, (y as f32 - r.y) / self.scale);
        (0..a.item_texts().len()).find(|i| a.item_rect(*i).contains(lx, ly) && a.is_visible(a.item_rect(*i))).map(ElemId::AboutItem)
    }

    fn about_info(&mut self, id: ElemId) -> Option<Info> {
        let ui = self.ui.as_ref()?;
        let a = ui.settings.as_ref()?.about.as_ref()?;
        let to_screen = |r: Rect| self.screen_rect(ui.about_local_to_px(r));
        let spec = match id {
            ElemId::AboutPane => {
                let mut i = Info::new(strings::menu_about(), Role::Pane, "AboutPanel");
                i.rect = self.screen_rect(ui.settings_rect_px());
                return Some(i);
            }
            ElemId::AboutVersion => {
                let r = a.version_rect();
                let mut i = Info::new(strings::about_version_label(&a.version), Role::Text, "AboutVersion");
                i.rect = to_screen(r);
                i.offscreen = !a.is_visible(r);
                return Some(i);
            }
            ElemId::AboutItem(n) => {
                let r = a.item_rect(n);
                let mut i = Info::new(a.item_texts().get(n)?.clone(), Role::Text, format!("AboutItem{n}"));
                i.rect = to_screen(r);
                i.offscreen = !a.is_visible(r);
                return Some(i);
            }
            ElemId::AboutClose => (about_panel::Part::Close, strings::about_close(), "AboutClose"),
            ElemId::AboutLicences => (about_panel::Part::Licences, strings::about_open_licenses(), "AboutLicences"),
            ElemId::AboutNotices => (about_panel::Part::Notices, strings::about_open_notices(), "AboutNotices"),
            _ => return None,
        };
        let (part, name, auto) = spec;
        let r = a.part_rect(part)?;
        let mut i = Info::new(name, Role::Button, auto);
        i.rect = to_screen(r);
        i.offscreen = part != about_panel::Part::Close && !a.is_visible(r);
        i.invoke = true;
        i.focusable = true;
        i.focused = a.focus == part;
        Some(i)
    }

    /// The line of the shortcuts panel under a client-pixel point.
    fn shortcuts_item_at(&self, x: i32, y: i32) -> Option<ElemId> {
        let p = self.shortcuts_ref()?;
        let r = self.ui.as_ref()?.settings_rect_px();
        let (lx, ly) = ((x as f32 - r.x) / self.scale, (y as f32 - r.y) / self.scale);
        p.items()
            .iter()
            .position(|i| i.rect.contains(lx, ly) && p.is_visible(i.rect))
            .map(ElemId::ShortcutsItem)
    }

    fn shortcuts_info(&mut self, id: ElemId) -> Option<Info> {
        let ui = self.ui.as_ref()?;
        let p = ui.shortcuts_ref()?;
        let to_screen = |r: Rect| self.screen_rect(ui.about_local_to_px(r));
        let mut i = match id {
            ElemId::ShortcutsPane => {
                let mut i = Info::new(strings::shortcuts_title(), Role::Pane, "ShortcutsPanel");
                i.rect = self.screen_rect(ui.settings_rect_px());
                return Some(i);
            }
            ElemId::ShortcutsItem(n) => {
                let item = p.items().into_iter().nth(n)?;
                let mut i = Info::new(item.name, Role::Text, format!("ShortcutsItem{n}"));
                i.rect = to_screen(item.rect);
                i.offscreen = !p.is_visible(item.rect);
                return Some(i);
            }
            ElemId::ShortcutsClose => {
                Info::new(strings::shortcuts_close(), Role::Button, "ShortcutsClose")
            }
            _ => return None,
        };
        i.rect = to_screen(p.part_rect(shortcuts_panel::Part::Close));
        i.invoke = true;
        i.focusable = true;
        i.focused = p.focus_visible;
        Some(i)
    }

    fn playlist_info(&self, id: ElemId) -> Option<Info> {
        use playlist_panel::Part;
        let ui = self.ui.as_ref()?;
        let panel = ui.playlist_ref()?;
        let to_screen = |r: Rect| self.screen_rect(ui.about_local_to_px(r));
        let title = strings::text(strings::Key::PlaylistTitle);
        let info = match id {
            ElemId::PlaylistPane => {
                let mut i = Info::new(title, Role::Pane, "PlaylistPanel");
                i.rect = self.screen_rect(ui.settings_rect_px());
                i
            }
            ElemId::PlaylistList => {
                let mut i = Info::new(title, Role::List, "PlaylistList");
                i.rect = to_screen(panel.list_rect());
                i
            }
            ElemId::PlaylistClose => {
                let mut i = Info::new(strings::text(strings::Key::PlaylistClose), Role::Button, "PlaylistClose");
                i.rect = to_screen(panel.close_rect());
                i.invoke = true;
                i.focusable = true;
                i.focused = panel.focus == Part::Close;
                i
            }
            ElemId::PlaylistItem(index) => {
                let mut i = Info::new(panel.names().get(index)?.as_str(), Role::ListItem, format!("PlaylistItem{index}"));
                let rect = panel.visible_row_rect(index);
                i.rect = rect.map_or([0.0; 4], to_screen);
                i.offscreen = rect.is_none();
                i.invoke = true;
                i.focusable = true;
                i.focused = panel.focus == Part::File(index);
                i.selected = Some(index == panel.current);
                i
            }
            _ => return None,
        };
        Some(info)
    }

    pub fn uia_info(&mut self, id: ElemId) -> Option<Info> {
        match id {
            ElemId::Root => None,
            ElemId::Bar(w) => self.bar_info(w),
            ElemId::Orient => self.orient_info(),
            ElemId::AudioTitle | ElemId::AudioDetails => {
                let details = id == ElemId::AudioDetails;
                let (text, r) = self.ui.as_ref()?.audio_label(details)?;
                let mut info = Info::new(text, Role::Text, if details { "AudioDetails" } else { "AudioTitle" });
                info.rect = self.screen_rect(r);
                Some(info)
            }
            _ if self.settings_open && self.about_open => self.about_info(id),
            _ if self.settings_open && self.shortcuts_open => self.shortcuts_info(id),
            _ if self.settings_open && self.playlist_open => self.playlist_info(id),
            _ if self.settings_open => self.settings_info(id),
            _ => None,
        }
    }

    /// Element under a screen point.
    pub fn uia_hit(&mut self, x: f64, y: f64) -> Option<ElemId> {
        let mut p = POINT { x: x.round() as i32, y: y.round() as i32 };
        // SAFETY: valid point for the conversion.
        unsafe {
            let _ = ScreenToClient(self.hwnd, &mut p);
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
            && !self.about_open
            && !self.shortcuts_open
            && !self.playlist_open
            && let Some(hit) = self.ui.as_ref().and_then(|u| u.settings_hit(p.x, p.y))
        {
            return Some(match hit {
                Some(Part::Close) => ElemId::SettingsClose,
                Some(Part::Segment(i, j)) => self
                    .ui
                    .as_ref()
                    .and_then(|u| u.settings.as_ref())
                    .and_then(|s| s.model.rows.get(i))
                    .and_then(|r| u8::try_from(j).ok().map(|j| ElemId::SettingSegment(r.id, j)))
                    .unwrap_or(ElemId::SettingsPane),
                Some(Part::Previous(i) | Part::Next(i) | Part::Toggle(i)) => self
                    .ui
                    .as_ref()
                    .and_then(|u| u.settings.as_ref())
                    .and_then(|s| s.model.rows.get(i))
                    .map_or(ElemId::SettingsPane, |r| ElemId::SettingRow(r.id)),
                None => ElemId::SettingsPane,
            });
        }
        if self.orient_hit(p.x, p.y) {
            return Some(ElemId::Orient);
        }
        if self.win.audio && let Some(ui) = &self.ui {
            for (details, id) in [(false, ElemId::AudioTitle), (true, ElemId::AudioDetails)] {
                if ui.audio_label(details).is_some_and(|(_, r)| r.contains(p.x as f32, p.y as f32)) {
                    return Some(id);
                }
            }
        }
        self.hit(p.x, p.y).map(ElemId::Bar)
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
        if self.settings_open {
            return self.ui.as_ref().and_then(|u| u.settings.as_ref()).and_then(|s| match s.model.focus {
                Stop::Close => Some(ElemId::SettingsClose),
                Stop::Row(i) => s.model.rows.get(i).map(|r| ElemId::SettingRow(r.id)),
            });
        }
        self.focus.map(ElemId::Bar)
    }

    /// Tells assistive technology where the keyboard focus went.
    pub(super) fn notify_focus_changed(&mut self) {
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
                let usable = self.orient_state().is_some();
                if usable {
                    self.reset_view();
                }
                usable
            }
            ElemId::SettingsClose => self.settings_click(Part::Close),
            ElemId::SettingRow(row_id) => {
                let Some(i) = self.settings_row_index(row_id) else { return false };
                let invokable = self
                    .settings_model()
                    .and_then(|m| m.rows.get(i))
                    .is_some_and(|r| matches!(r.control, Control::Stepper { .. } | Control::Action { .. }));
                invokable && self.settings_click(Part::Next(i))
            }
            ElemId::AboutClose => self.about_click(about_panel::Part::Close),
            ElemId::AboutLicences => self.about_click(about_panel::Part::Licences),
            ElemId::AboutNotices => self.about_click(about_panel::Part::Notices),
            ElemId::ShortcutsClose => self.shortcuts_click(shortcuts_panel::Part::Close),
            ElemId::PlaylistClose => self.playlist_activate(playlist_panel::Part::Close),
            ElemId::PlaylistItem(index) => self.playlist_activate(playlist_panel::Part::File(index)),
            _ => false,
        };
        self.flush();
        done
    }

    pub fn uia_toggle(&mut self, id: ElemId) -> bool {
        let done = match id {
            ElemId::SettingRow(row_id) => {
                let Some(i) = self.settings_row_index(row_id) else { return false };
                let toggleable = self
                    .settings_model()
                    .and_then(|m| m.rows.get(i))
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
            ElemId::SettingSegment(row_id, j) => self
                .settings_row_index(row_id)
                .is_some_and(|i| self.settings_click(Part::Segment(i, usize::from(j)))),
            ElemId::PlaylistItem(index) => self.playlist_activate(playlist_panel::Part::File(index)),
            _ => false,
        };
        self.flush();
        done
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
        let done = match id {
            ElemId::Bar(WidgetId::Seek) if self.cast_active() && self.view_duration() > 0.0 => {
                self.cast_seek_to(value);
                true
            }
            ElemId::Bar(WidgetId::Seek) if self.st.duration > 0.0 => {
                let target = value.clamp(0.0, self.st.duration);
                self.engine.run_keyed("seek", move |p| p.seek_absolute(target));
                self.seek_shown = Some((target, Instant::now() + theme::SEEK_SETTLE));
                self.sync_bar();
                true
            }
            ElemId::Bar(WidgetId::Volume) => {
                self.set_volume(value, false);
                true
            }
            _ => false,
        };
        self.flush();
        done
    }

    fn settings_row_index(&self, id: RowId) -> Option<usize> {
        self.ui
            .as_ref()?
            .settings
            .as_ref()?
            .model
            .rows
            .iter()
            .position(|r| r.id == id)
    }

    fn settings_click(&mut self, part: Part) -> bool {
        if !self.settings_open {
            return false;
        }
        let Some(outcome) = self.settings_model().map(|m| m.click(part)) else { return false };
        if outcome == Outcome::None {
            return false;
        }
        self.settings_outcome(outcome);
        true
    }
}

fn settings_elem_children(panel: &SettingsPanel, id: ElemId) -> Vec<ElemId> {
    match id {
        ElemId::SettingsPane => std::iter::once(ElemId::SettingsClose)
            .chain(panel.rows.iter().map(|r| ElemId::SettingRow(r.id)))
            .collect(),
        ElemId::SettingRow(row_id) => {
            let Some(row) = panel.rows.iter().find(|r| r.id == row_id) else {
                return Vec::new();
            };
            match &row.control {
                Control::Segmented { options, .. } => (0..options.len())
                    .filter_map(|j| u8::try_from(j).ok().map(|j| ElemId::SettingSegment(row_id, j)))
                    .collect(),
                _ => Vec::new(),
            }
        }
        _ => Vec::new(),
    }
}

fn settings_elem_parent(panel: &SettingsPanel, id: ElemId) -> Option<ElemId> {
    match id {
        ElemId::SettingRow(row_id) => panel.rows.iter().any(|r| r.id == row_id).then_some(ElemId::SettingsPane),
        ElemId::SettingSegment(row_id, j) => panel
            .rows
            .iter()
            .find(|r| r.id == row_id)
            .is_some_and(|r| matches!(&r.control, Control::Segmented { options, .. } if usize::from(j) < options.len()))
            .then_some(ElemId::SettingRow(row_id)),
        _ => None,
    }
}

fn settings_elem_info(panel: &SettingsPanel, id: ElemId) -> Option<(Info, Option<Rect>)> {
    match id {
        ElemId::SettingsPane => Some((Info::new(strings::settings_title(), Role::Pane, "SettingsPanel"), None)),
        ElemId::SettingsClose => {
            let mut info = Info::new(strings::settings_close(), Role::Button, "SettingsClose");
            info.invoke = true;
            info.focusable = true;
            info.focused = panel.focus == Stop::Close;
            Some((info, Some(SettingsPanel::close_rect())))
        }
        ElemId::SettingRow(row_id) => {
            let i = panel.rows.iter().position(|r| r.id == row_id)?;
            let row = &panel.rows[i];
            let mut info = Info::new(row.label, Role::Group, format!("Setting{}", row.id as usize));
            let focused = panel.focus == Stop::Row(i);
            match &row.control {
                Control::Switch { on } => {
                    info.role = Role::CheckBox;
                    info.toggle = Some(*on);
                    info.help = row.hint_text().map(str::to_string);
                    info.focusable = true;
                    info.focused = focused;
                }
                Control::Stepper { .. } | Control::Action { .. } => {
                    info.role = Role::Button;
                    info.invoke = true;
                    info.value = Some(row.selected_label());
                    info.help = row.hint_text().map(str::to_string).or_else(|| info.value.clone());
                    info.enabled = !matches!(row.control, Control::Action { enabled: false, .. });
                    info.focusable = true;
                    info.focused = focused;
                }
                Control::Segmented { .. } => {
                    info.role = Role::Group;
                    info.help = row.hint_text().map(str::to_string);
                    info.focusable = true;
                    info.focused = focused;
                }
                Control::Info { value } => {
                    info.role = Role::Text;
                    info.value = Some(value.clone());
                    info.help = row.hint_text().map(str::to_string);
                    info.focusable = false;
                    info.focused = false;
                }
            }
            Some((info, Some(panel.control_rect(i))))
        }
        ElemId::SettingSegment(row_id, j) => {
            let i = panel.rows.iter().position(|r| r.id == row_id)?;
            let row = &panel.rows[i];
            let Control::Segmented { options, selected, .. } = &row.control else { return None };
            let idx = usize::from(j);
            let label = options.get(idx)?.clone();
            let disabled = row.is_disabled(idx);
            let mut info = Info::new(label, Role::RadioButton, format!("Setting{}Choice{j}", row.id as usize));
            info.enabled = !disabled;
            info.focusable = !disabled;
            info.selected = Some(!disabled && *selected == idx);
            info.focused = !disabled && panel.focus == Stop::Row(i) && *selected == idx;
            info.help = row.hint_text().map(str::to_string);
            Some((info, panel.segment_rect(i, idx)))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use lanterna_core::Settings;

    use super::*;
    use crate::speech::gpu::{CpuInfo, GIB, GpuInfo, Hardware};
    use crate::speech::logic::Gpu;
    use crate::ui::settings_panel::{ModelsView, UpdateCheckStatus, rows_with};

    fn make_hw(gpu: Gpu, vram: u64) -> Arc<Hardware> {
        Arc::new(Hardware {
            gpu: GpuInfo { kind: gpu, name: if gpu == Gpu::None { String::new() } else { "Card".into() }, vram, index: 0 },
            cpu: CpuInfo { name: "Ryzen".into(), logical: 12, avx2: true, ram_total: 16 * GIB },
        })
    }

    #[test]
    fn uia_providers_survive_a_row_rebuild() {
        let s = Settings::default();
        let gpu_view = ModelsView::from_hardware(Some(make_hw(Gpu::Discrete, 12 * GIB)), 8 * GIB, None);
        let cpu_view = ModelsView::from_hardware(Some(make_hw(Gpu::None, 0)), 8 * GIB, None);

        let mut panel = SettingsPanel::new(rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &gpu_view), 700.0);
        let translate_auto = ElemId::SettingRow(RowId::TranslateAuto);
        let tr_light = ElemId::SettingSegment(RowId::TranslationModel, 1);
        let proc_check = ElemId::SettingRow(RowId::ProcessorCheck);

        let before_code = translate_auto.code();
        let (before_info, _) = settings_elem_info(&panel, translate_auto).expect("TranslateAuto present");
        assert_eq!(before_info.automation_id, format!("Setting{}", RowId::TranslateAuto as usize));
        assert!(settings_elem_info(&panel, proc_check).is_none(), "ProcessorCheck absent on 12 GiB GPU");
        assert_eq!(settings_elem_parent(&panel, proc_check), None);

        // Rebuild with ProcessorCheck inserted directly before TranslateAuto.
        panel.set_rows(rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &cpu_view));
        assert_eq!(translate_auto.code(), before_code);
        let (after_info, _) = settings_elem_info(&panel, translate_auto).expect("TranslateAuto still resolves to itself");
        assert_eq!(after_info.name, before_info.name);
        assert_eq!(after_info.automation_id, before_info.automation_id);
        assert_eq!(settings_elem_parent(&panel, tr_light), Some(ElemId::SettingRow(RowId::TranslationModel)));
        let (proc_info, _) = settings_elem_info(&panel, proc_check).expect("ProcessorCheck now available");
        assert_eq!(proc_info.automation_id, format!("Setting{}", RowId::ProcessorCheck as usize));
        assert!(settings_elem_children(&panel, ElemId::SettingsPane).contains(&proc_check));

        // Rebuild back without ProcessorCheck: its provider becomes unavailable, never aliasing TranslateAuto.
        panel.set_rows(rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &gpu_view));
        assert!(settings_elem_info(&panel, proc_check).is_none(), "vanished row must be unavailable");
        assert_eq!(settings_elem_parent(&panel, proc_check), None);
        assert!(settings_elem_children(&panel, proc_check).is_empty());
        assert_eq!(
            settings_elem_info(&panel, translate_auto).unwrap().0.automation_id,
            before_info.automation_id
        );
    }

    #[test]
    fn a_disabled_segment_is_reported_not_enabled_nor_focusable() {
        let s = Settings::default();
        // 6 GiB discrete GPU: TranslationModel Accurate (choice 2) is disabled; Auto (0) and Light (1) enabled.
        let view_6gb = ModelsView::from_hardware(Some(make_hw(Gpu::Discrete, 6 * GIB)), 8 * GIB, None);
        let panel_6gb = SettingsPanel::new(rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &view_6gb), 700.0);

        let (disabled_seg, disabled_rect) =
            settings_elem_info(&panel_6gb, ElemId::SettingSegment(RowId::TranslationModel, 2)).unwrap();
        assert!(!disabled_seg.enabled);
        assert!(!disabled_seg.focusable);
        assert_eq!(disabled_seg.selected, Some(false));
        assert!(!disabled_seg.focused);
        assert!(disabled_rect.is_some());

        let (enabled_seg, _) =
            settings_elem_info(&panel_6gb, ElemId::SettingSegment(RowId::TranslationModel, 0)).unwrap();
        assert!(enabled_seg.enabled);
        assert!(enabled_seg.focusable);
        assert_eq!(enabled_seg.selected, Some(true));

        // Info row (GraphicsCard) is never focusable.
        let (gpu_info, _) = settings_elem_info(&panel_6gb, ElemId::SettingRow(RowId::GraphicsCard)).unwrap();
        assert_eq!(gpu_info.role, Role::Text);
        assert!(!gpu_info.focusable);
        assert!(!gpu_info.focused);

        // No GPU: SpeechModel Accurate (choice 1) is disabled and not focusable.
        let view_no_gpu = ModelsView::from_hardware(Some(make_hw(Gpu::None, 0)), 8 * GIB, None);
        let panel_no_gpu = SettingsPanel::new(rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &view_no_gpu), 700.0);
        let (speech_acc, _) = settings_elem_info(&panel_no_gpu, ElemId::SettingSegment(RowId::SpeechModel, 1)).unwrap();
        assert!(!speech_acc.enabled);
        assert!(!speech_acc.focusable);
        assert_eq!(speech_acc.selected, Some(false));
    }
}
