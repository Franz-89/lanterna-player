//! The context menu on the application side: building its state, anchoring it and running the
//! chosen action.

use lanterna_core::TrackKind;
use windows::Win32::Foundation::{LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use super::{App, WM_FILE_PICKED, WM_MENU_REQUEST};
use crate::dialogs::{self, PickKind};
use crate::input::Command;
use crate::menu::{self, Action, Anchor, Entry, MenuState, TrackItem};
use crate::strings;
use crate::ui::widgets::WidgetId;
use crate::window;

impl App {
    fn post_menu_request(&mut self, anchor: Anchor) {
        self.pending_menu = Some(anchor);
        self.show_cursor();
        // SAFETY: posting to our own window; the menu runs from the message loop, outside any borrow.
        unsafe {
            let _ = PostMessageW(Some(self.hwnd), WM_MENU_REQUEST, WPARAM(0), LPARAM(0));
        }
    }

    /// Menu at a screen position (right click).
    pub fn request_menu_at(&mut self, screen: (i32, i32)) {
        self.post_menu_request(Anchor { x: screen.0, y: screen.1, avoid: None });
    }

    /// Menu opening above a control of the bar.
    pub(super) fn request_menu_from_button(&mut self, id: WidgetId) {
        let Some(ui) = self.ui.as_ref() else { return };
        let Some(w) = ui.bar.widget(id) else { return };
        let bar = ui.bar_rect_px();
        let s = self.scale;
        let mut tl = POINT { x: (bar.x + w.rect.x * s) as i32, y: (bar.y + w.rect.y * s) as i32 };
        let mut br = POINT { x: (bar.x + w.rect.right() * s) as i32, y: (bar.y + (w.rect.y + w.rect.h) * s) as i32 };
        // SAFETY: valid points for the conversion.
        unsafe {
            let _ = ClientToScreen(self.hwnd, &mut tl);
            let _ = ClientToScreen(self.hwnd, &mut br);
        }
        let avoid = RECT { left: tl.x, top: tl.y, right: br.x, bottom: br.y };
        self.post_menu_request(Anchor { x: br.x, y: tl.y, avoid: Some(avoid) });
    }

    /// Menu from the keyboard (menu key, Shift+F10): at the middle of the window.
    pub(super) fn request_menu_at_keyboard_spot(&mut self) {
        let (w, h) = self.client();
        let mut p = POINT { x: w / 2, y: h / 2 };
        // SAFETY: valid point for the conversion.
        unsafe {
            let _ = ClientToScreen(self.hwnd, &mut p);
        }
        self.request_menu_at((p.x, p.y));
    }

    fn track_items(&self, kind: TrackKind) -> Vec<TrackItem> {
        let Some(info) = self.info.as_ref() else { return Vec::new() };
        info.tracks
            .iter()
            .filter(|t| t.kind == kind)
            .map(|t| TrackItem { id: t.id, label: strings::track_label(t.title.as_deref(), t.lang.as_deref(), t.id) })
            .collect()
    }

    pub(super) fn menu_state(&self) -> MenuState {
        MenuState {
            has_media: self.has_media,
            audio_mode: self.win.audio,
            audio: self.track_items(TrackKind::Audio),
            audio_current: self.st.audio_track,
            subtitles: self.track_items(TrackKind::Subtitle),
            subtitle_current: self.st.subtitle_track,
            speed: self.st.speed,
            aspect: self.aspect,
            projection: self.proj_choice,
            is_360: self.is_360(),
            topmost: self.topmost,
            pip: self.win.is_pip(),
        }
    }

    /// Hands the pending menu to the window procedure, which runs it outside the state borrow.
    pub fn take_menu(&mut self) -> Option<(Vec<Entry>, Anchor)> {
        let anchor = self.pending_menu.take()?;
        self.menu_open = true;
        Some((menu::build(&self.menu_state()), anchor))
    }

    pub fn menu_closed(&mut self, action: Option<Action>) {
        self.menu_open = false;
        self.activity();
        if let Some(a) = action {
            self.on_menu_action(a);
        }
        self.flush();
    }

    fn on_menu_action(&mut self, action: Action) {
        match action {
            Action::Audio(id) => {
                self.st.audio_track = Some(id);
                self.engine.run("audio track", move |p| p.select_audio(id));
                let label = self.track_items(TrackKind::Audio).into_iter().find(|t| t.id == id).map(|t| t.label);
                self.osd(&strings::audio_track(&label.unwrap_or_default()));
            }
            Action::Subtitle(id) => {
                self.st.subtitle_track = id;
                self.engine.run("subtitle track", move |p| p.select_subtitle(id));
                self.sync_bar();
                let text = match id {
                    Some(id) => {
                        let label = self.menu_state().subtitles.into_iter().find(|t| t.id == id).map(|t| t.label);
                        strings::subtitle_track(&label.unwrap_or_default())
                    }
                    None => strings::subtitles_off().to_string(),
                };
                self.osd(&text);
            }
            Action::LoadSubtitles => dialogs::pick_file(self.hwnd, WM_FILE_PICKED, PickKind::Subtitles),
            Action::Speed(v) => self.set_speed(v),
            Action::Aspect(a) if !self.win.audio => {
                self.aspect = a;
                let ratio = a.ratio();
                self.engine.run("aspect ratio", move |p| p.set_aspect_override(ratio));
                if self.win.is_pip() {
                    window::refit_pip(self.hwnd, self.display_aspect());
                }
                self.osd(&strings::aspect_ratio(a.label()));
            }
            Action::Aspect(_) => {}
            Action::Projection(choice) => self.set_projection_choice(choice),
            Action::ResetView => self.execute(Command::ResetView),
            Action::ToggleTopmost => {
                self.topmost = !self.topmost;
                window::set_topmost(self.hwnd, self.topmost);
            }
            Action::TogglePip => self.execute(Command::TogglePip),
            Action::OpenFile => self.execute(Command::OpenFile),
            Action::OpenSettings => self.execute(Command::OpenSettings),
            Action::Screenshot => self.execute(Command::Screenshot),
            Action::OpenAbout => self.open_about(),
        }
    }
}
