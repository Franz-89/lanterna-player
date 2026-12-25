//! The panel laid over the video: the settings, about, shortcuts, playlist or gear panel, drawn in panel-local
//! coordinates (the origin is the panel's top-left corner). The models are the core's. The layer places the glass body and fades and slides it in.

use lanterna_core::panels::gear::gear_width;
use lanterna_core::panels::{close_rect, scroll_thumb, viewport_height};

use super::about::AboutPanel;
use super::convert::ConvertPanel;
use super::gear::GearPanel;
use super::photo_edit::EditUi;
use super::playlist::PlaylistPanel;
use super::settings::SettingsPanel;
use super::shortcuts::ShortcutsPanel;
use crate::controls::layout::Rect;
use crate::draw::icons::Icon;
use crate::draw::paint::{Align, Font, Painter};
use crate::theme::{self, Color};

/// What the panel slot shows.
pub enum Panel {
    Settings(SettingsPanel),
    About(AboutPanel),
    Shortcuts(ShortcutsPanel),
    Playlist(PlaylistPanel),
    /// The small settings panel above the bar's gear button.
    Gear(GearPanel),
    /// The photo editor.
    Edit(Box<EditUi>),
    /// The panel that converts files.
    Convert(Box<ConvertPanel>),
}

impl Panel {
    /// Brings the panel in line with a window `client_w` wide and room for a panel `height` tall.
    pub fn set_size(&mut self, client_w: f32, height: f32) {
        match self {
            Panel::Settings(p) => p.set_height(height),
            Panel::About(p) => p.set_height(height),
            Panel::Shortcuts(p) => p.set_size(ShortcutsPanel::width_for(client_w), height),
            Panel::Playlist(p) => p.set_size(PlaylistPanel::width_for(client_w), height),
            Panel::Gear(p) => {
                p.width = gear_width(client_w);
                p.set_max_height(height);
            }
            Panel::Edit(p) => {
                p.panel.set_height(height);
                p.height = height;
            }
            Panel::Convert(p) => p.set_size(theme::SETTINGS_W, height),
        }
    }

    /// Width of the panel in a window `client_w` wide: the settings and about panels are fixed,
    /// the shortcuts panel is as wide as the window allows.
    pub fn width_for(&self, client_w: f32) -> f32 {
        match self {
            Panel::Shortcuts(_) => ShortcutsPanel::width_for(client_w),
            Panel::Playlist(_) => PlaylistPanel::width_for(client_w),
            Panel::Gear(_) => gear_width(client_w),
            _ => theme::SETTINGS_W,
        }
    }

    pub fn height(&self) -> f32 {
        match self {
            Panel::Settings(p) => p.height,
            Panel::About(p) => p.height,
            Panel::Shortcuts(p) => p.height,
            Panel::Playlist(p) => p.height,
            Panel::Gear(p) => p.height(),
            Panel::Edit(p) => p.height,
            Panel::Convert(p) => p.height,
        }
    }

    pub fn draw(&self, p: &Painter) {
        match self {
            Panel::Settings(s) => crate::panels::settings::draw::draw_settings(p, s),
            Panel::About(a) => crate::panels::about::draw::draw_about(p, a),
            Panel::Shortcuts(s) => crate::panels::shortcuts::draw(s, p),
            Panel::Playlist(l) => crate::panels::playlist::draw(l, p),
            Panel::Gear(g) => crate::panels::gear::draw::draw(g, p),
            Panel::Edit(e) => crate::panels::photo_edit::draw::draw_edit(p, e),
            Panel::Convert(c) => crate::panels::convert::draw(c, p),
        }
    }
}

/// The fill of `part` for the current hover and press; `None` is the resting fill.
pub(crate) fn highlight<P: PartialEq>(
    hot: Option<P>,
    pressed: Option<P>,
    part: P,
) -> Option<Color> {
    let part = Some(part);
    if pressed == part {
        Some(theme::PRESSED_BG)
    } else if hot == part {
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
    let close = close_rect(w);
    draw_header(
        p,
        title,
        Rect::new(x, 18.0, inner - 44.0, 36.0),
        close,
        close_bg,
        close_focused,
        Rect::new(x, head - 10.0, inner, p.hairline),
    );

    let viewport = viewport_height(height);
    p.push_clip(Rect::new(0.0, head, w, viewport));
    content();
    p.pop();
    draw_scrollbar(p, w - 9.0, head, viewport, scroll, max_scroll, 0.0);
}

/// Title, round close button (with its optional hover or press fill and focus ring) and the separator line
/// under the header, shared by every panel.
pub(crate) fn draw_header(
    p: &Painter,
    title: &str,
    title_rect: Rect,
    close: Rect,
    close_bg: Option<Color>,
    close_focused: bool,
    separator: Rect,
) {
    p.text(title, title_rect, Align::Left, Font::TITLE, theme::TEXT);
    p.fill_rrect(close, close.h / 2.0, close_bg.unwrap_or(theme::BUTTON_BG));
    p.stroke_rrect(close, close.h / 2.0, p.hairline, theme::BUTTON_BORDER);
    let (cx, cy) = close.center();
    p.icon(Icon::Close, cx, cy, theme::PANEL_ICON_SIZE, theme::ICON);
    if close_focused {
        p.focus(close, close.h / 2.0);
    }
    p.fill_rrect(separator, 0.0, theme::BUTTON_BORDER);
}

/// The thin scroll bar at `x`, absent when everything fits.
pub(crate) fn draw_scrollbar(
    p: &Painter,
    x: f32,
    top: f32,
    viewport: f32,
    scroll: f32,
    max_scroll: f32,
    min_thumb: f32,
) {
    if let Some((y, h)) = scroll_thumb(top, viewport, scroll, max_scroll, min_thumb) {
        p.fill_rrect(Rect::new(x, y, 3.0, h), 1.5, theme::SLIDER_BUFFERED);
    }
}
