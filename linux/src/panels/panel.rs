//! The side panel laid over the video: the settings, about, shortcuts or playlist panel, drawn in panel-local
//! coordinates (the origin is the panel's top-left corner) like windows/src/panels/settings/settings_panel.rs and
//! about_panel.rs. The layer places the glass body and fades and slides it in.

use super::about::AboutPanel;
use super::playlist::PlaylistPanel;
use super::settings::SettingsPanel;
use super::shortcuts::ShortcutsPanel;
use crate::controls::layout::Rect;
use crate::controls::model::Icon;
use crate::draw::paint::{Align, Font, Painter};
use crate::theme::{self, Color};

/// What the panel slot shows.
pub enum Panel {
    Settings(SettingsPanel),
    About(AboutPanel),
    Shortcuts(ShortcutsPanel),
    Playlist(PlaylistPanel),
}

impl Panel {
    /// Brings the panel in line with a window `client_w` wide and a panel `height` tall.
    pub fn set_size(&mut self, client_w: f32, height: f32) {
        match self {
            Panel::Settings(p) => p.set_height(height),
            Panel::About(p) => p.set_height(height),
            Panel::Shortcuts(p) => p.set_size(ShortcutsPanel::width_for(client_w), height),
            Panel::Playlist(p) => p.set_size(PlaylistPanel::width_for(client_w), height),
        }
    }

    /// Width of the panel in a window `client_w` wide: the settings and about panels are fixed,
    /// the shortcuts panel is as wide as the window allows.
    pub fn width_for(&self, client_w: f32) -> f32 {
        match self {
            Panel::Shortcuts(_) => ShortcutsPanel::width_for(client_w),
            Panel::Playlist(_) => PlaylistPanel::width_for(client_w),
            _ => theme::SETTINGS_W,
        }
    }

    pub fn height(&self) -> f32 {
        match self {
            Panel::Settings(p) => p.height,
            Panel::About(p) => p.height,
            Panel::Shortcuts(p) => p.height,
            Panel::Playlist(p) => p.height,
        }
    }

    pub fn draw(&self, p: &Painter) {
        match self {
            Panel::Settings(s) => crate::panels::settings::draw::draw_settings(p, s),
            Panel::About(a) => crate::panels::about::draw::draw_about(p, a),
            Panel::Shortcuts(s) => s.draw(p),
            Panel::Playlist(l) => l.draw(p),
        }
    }
}

pub(crate) fn highlight(hot: bool, pressed: bool) -> Option<Color> {
    if pressed {
        Some(theme::PRESSED_BG)
    } else if hot {
        Some(theme::HOVER_BG)
    } else {
        None
    }
}

/// What the frame shared by both panels shows.
pub(crate) struct Frame<'a> {
    pub(crate) title: &'a str,
    pub(crate) close_bg: Option<Color>,
    pub(crate) close_focused: bool,
    pub(crate) height: f32,
    pub(crate) max_scroll: f32,
    pub(crate) scroll: f32,
}

/// Title, close button, separator and clipped scroll area shared by both panels.
pub(crate) fn frame(p: &Painter, f: Frame, content: impl FnOnce()) {
    let Frame {
        title,
        close_bg,
        close_focused,
        height,
        max_scroll,
        scroll,
    } = f;
    let w = theme::SETTINGS_W;
    let x = theme::SETTINGS_PAD;
    let head = theme::SETTINGS_HEADER_H;
    let inner = w - 2.0 * x;
    p.text(
        title,
        Rect::new(x, 18.0, inner - 44.0, 36.0),
        Align::Left,
        Font::TITLE,
        theme::TEXT,
    );
    let close = Rect::new(w - x - 36.0, 18.0, 36.0, 36.0);
    p.fill_rrect(close, close.h / 2.0, close_bg.unwrap_or(theme::BUTTON_BG));
    p.stroke_rrect(close, close.h / 2.0, p.hairline, theme::BUTTON_BORDER);
    let (cx, cy) = close.center();
    p.icon(Icon::Close, cx, cy, theme::CHEVRON_SIZE, theme::ICON);
    if close_focused {
        p.focus(close, close.h / 2.0);
    }
    p.fill_rrect(
        Rect::new(x, head - 10.0, inner, p.hairline),
        0.0,
        theme::BUTTON_BORDER,
    );

    let viewport = (height - head - 8.0).max(0.0);
    p.push_clip(Rect::new(0.0, head, w, viewport));
    content();
    p.pop();
    if max_scroll > 0.0 {
        let h = viewport * viewport / (viewport + max_scroll);
        let y = head + (viewport - h) * scroll / max_scroll;
        p.fill_rrect(Rect::new(w - 9.0, y, 3.0, h), 1.5, theme::SLIDER_BUFFERED);
    }
}
