//! Audio mode: the small player window an audio file gets, and its remembered width.

use crate::pip::{PIP, PipSaved};
use crate::theme;
use crate::window::Initial;
use crate::window::{monitor_size, normal_size};
use adw::prelude::*;
use lanterna_core::common::audio_window::{
    content_height, fit_panel_height, fit_width, load_panel_height, load_width, panel_share,
    save_panel_height, save_width,
};
use lanterna_core::media::profile::WindowLayout;

// ---------------------------------------------------------------------------------- audio window

/// Audio window state: the small player window an audio file gets (see `docs/agent/features/audio-mode.md`).
/// Like Picture-in-Picture it is the same window with another size; the video window it replaced
/// is kept to be given back. Wayland gives an app no say over where its window is, so it stays
/// where the compositor has it.
#[derive(Debug)]
pub(crate) struct AudioState {
    /// `Compact` from `enter_audio` to `leave_audio`.
    layout: WindowLayout,
    /// The video window to give back when a video is opened (and what is saved at close).
    pub(crate) video: Option<PipSaved>,
    /// Width of the compact window, remembered apart from the video window's size.
    width: Option<u32>,
    /// The window has been given the compact size (and so rejects maximizing).
    fitted: bool,
    /// Height of the header bar above the content, as last measured.
    top: i32,
    /// Where the width is kept between runs, and the width last written there.
    dir: Option<std::path::PathBuf>,
    stored: Option<u32>,
    /// The panel under the player is open. Kept from one audio file to the next.
    panel: bool,
    /// The height the panel opens with, and the one last written.
    panel_height: Option<u32>,
    panel_stored: Option<u32>,
    /// The height last asked of the window, and whether the window has had it: only then is
    /// another height the user's doing and not the compositor's.
    asked: Option<i32>,
    settled: bool,
}

impl Default for AudioState {
    fn default() -> Self {
        AudioState {
            layout: WindowLayout::Full,
            video: None,
            width: None,
            fitted: false,
            top: 0,
            dir: None,
            stored: None,
            panel: false,
            panel_height: None,
            panel_stored: None,
            asked: None,
            settled: false,
        }
    }
}

thread_local! {
    pub(crate) static AUDIO: std::cell::RefCell<AudioState> = std::cell::RefCell::new(AudioState::default());
}

/// Smallest height the header bar has (libadwaita); used until the real one is measured.
pub const HEADER_MIN_H: i32 = 47;

/// The window is the compact audio one (not necessarily at its compact size: it may be full screen).
pub fn is_compact() -> bool {
    AUDIO.with(|a| a.borrow().layout == WindowLayout::Compact)
}

/// Width the compact window opens with: the remembered one (never below the minimum, never wider
/// than `max`, the monitor) or the default.
pub fn audio_width(remembered: Option<u32>, max: Option<i32>) -> u32 {
    fit_width(
        remembered,
        theme::AUDIO_WINDOW_DEFAULT_W,
        theme::AUDIO_WINDOW_MIN_W,
        max.map(|m| m.max(0) as u32),
    )
}

/// Window size of the compact window of `width`, under a header bar `top` tall, with a panel
/// `panel` tall under the player.
pub fn audio_window_size(width: u32, top: i32, panel: Option<u32>) -> (i32, i32) {
    (width as i32, top + content_height(panel) as i32)
}

/// What the player leaves to the panel in a compact window `height` tall.
pub fn panel_room(height: i32, top: i32) -> u32 {
    panel_share((height - top).max(0) as u32)
}

/// The height a compact window `height` tall is brought back to: only the closed one has a fixed
/// height. With the panel open the window keeps what the user or the compositor gives it.
pub fn held_height(height: i32, top: i32, panel_open: bool) -> Option<i32> {
    let (_, closed) = audio_window_size(0, top, None);
    (!panel_open && height != closed).then_some(closed)
}

/// The height the panel is asked with: the remembered one or the default, within the room a
/// `screen` tall leaves.
pub fn open_panel_height(remembered: Option<u32>, screen: Option<i32>, top: i32) -> u32 {
    fit_panel_height(
        remembered,
        theme::AUDIO_PANEL_DEFAULT_H,
        theme::AUDIO_PANEL_MIN_H,
        screen.map(|h| panel_room(h - theme::WORK_MARGIN_H, top)),
    )
}

/// The panel height to remember from a window `height` tall on a `screen` tall: none before the
/// window has had the asked height (`settled`), nor for one too low to be a choice, nor for one
/// past the room the panel is asked within. That is a full-screen or maximized window whose size
/// came a frame apart from its state.
pub fn user_panel_height(height: i32, top: i32, settled: bool, screen: Option<i32>) -> Option<u32> {
    let most = screen.map(|h| panel_room(h - theme::WORK_MARGIN_H, top));
    Some(panel_room(height, top))
        .filter(|h| settled && *h >= theme::AUDIO_PANEL_MIN_H && most.is_none_or(|most| *h <= most))
}

/// The panel is open (it shows only in the compact window, not in full screen).
pub fn audio_panel_open() -> bool {
    AUDIO.with(|a| a.borrow().panel)
}

/// Opens or closes the panel; the window takes its new height at the next [`settle_audio`].
/// False when nothing changed: it opens only for an audio file.
pub fn set_audio_panel(open: bool) -> bool {
    let changed = AUDIO.with(|a| {
        let mut a = a.borrow_mut();
        if a.panel == open || (open && a.layout != WindowLayout::Compact) {
            return false;
        }
        a.panel = open;
        a.fitted = false;
        a.asked = None;
        a.settled = false;
        true
    });
    if changed && !open {
        persist_audio_width();
    }
    changed
}

/// Tells where the compact window's width is remembered, and reads it. Called once at start.
pub fn set_audio_dir(dir: &std::path::Path) -> Option<u32> {
    let width = load_width(dir, theme::AUDIO_WINDOW_MIN_W);
    let panel = load_panel_height(dir, theme::AUDIO_PANEL_MIN_H);
    AUDIO.with(|a| {
        let mut a = a.borrow_mut();
        a.dir = Some(dir.to_path_buf());
        a.stored = width;
        a.width = a.width.or(width);
        a.panel_stored = panel;
        a.panel_height = a.panel_height.or(panel);
    });
    width
}

/// Writes the compact window's width and the panel's height when they differ from what is stored.
/// Called when the audio window or the panel ends and when the application closes.
pub fn persist_audio_width() {
    let (dir, width) = AUDIO.with(|a| {
        let a = a.borrow();
        (a.dir.clone(), a.width.filter(|w| Some(*w) != a.stored))
    });
    if let (Some(dir), Some(width)) = (dir, width) {
        match save_width(&dir, width) {
            Ok(()) => AUDIO.with(|a| a.borrow_mut().stored = Some(width)),
            Err(e) => eprintln!("lanterna: cannot remember the audio window width: {e}"),
        }
    }
    let (dir, height) = AUDIO.with(|a| {
        let a = a.borrow();
        let new = a.panel_height.filter(|h| Some(*h) != a.panel_stored);
        (a.dir.clone(), new)
    });
    if let (Some(dir), Some(height)) = (dir, height) {
        match save_panel_height(&dir, height) {
            Ok(()) => AUDIO.with(|a| a.borrow_mut().panel_stored = Some(height)),
            Err(e) => eprintln!("lanterna: cannot remember the transcript height: {e}"),
        }
    }
}

/// Before the window exists: the file about to open is audio, so the window will be the compact
/// one at once, and a video opened later gets the size the window would have had.
pub fn prime_audio(video: &Initial, width: Option<u32>) {
    AUDIO.with(|a| {
        let mut a = a.borrow_mut();
        a.video = Some(PipSaved {
            size: (video.width, video.height),
            maximized: video.maximized,
        });
        a.width = width;
    });
}

/// The size the first window gets for an audio file.
pub fn audio_initial(width: Option<u32>, monitor: Option<(i32, i32)>) -> Initial {
    let width = audio_width(width, monitor.map(|m| m.0));
    let (width, height) = audio_window_size(width, HEADER_MIN_H, None);
    Initial {
        width,
        height,
        maximized: false,
        restored: true,
    }
}

/// The user (or the first allocation) gave the compact window this width.
pub fn note_audio_width(width: i32) {
    if width >= theme::AUDIO_WINDOW_MIN_W as i32 {
        AUDIO.with(|a| a.borrow_mut().width = Some(width as u32));
    }
}

/// Height of the header bar to put above the content: measured, or the libadwaita minimum.
pub fn header_height(header: &adw::HeaderBar) -> i32 {
    let h = header.height();
    if h > 0 { h } else { HEADER_MIN_H }
}

/// Switches `window` to the audio player: the compact window at the remembered width, or, when it
/// is maximized or full screen, the same window as it is (the big cover is drawn then) until it
/// is a normal window again. The video window it replaces is kept for [`leave_audio`].
pub fn enter_audio(window: &adw::ApplicationWindow, header: &adw::HeaderBar) {
    if is_compact() {
        return;
    }
    let (size, maximized) = if window.is_maximized() || window.is_fullscreen() {
        (window.default_size(), window.is_maximized())
    } else {
        (normal_size(window), false)
    };
    AUDIO.with(|a| {
        let mut a = a.borrow_mut();
        a.layout = WindowLayout::Compact;
        a.fitted = false;
        // A window primed at start, or Picture-in-Picture, already holds the video geometry to give back.
        a.video.get_or_insert(PipSaved { size, maximized });
    });
    header.set_decoration_layout(Some(":close"));
    settle_audio(window, header);
}

/// Picture-in-Picture gives way to the audio window: its saved video geometry (size and maximized
/// state) is what the audio window gives back, not the compact size the window has now.
pub fn pip_into_audio(window: &adw::ApplicationWindow, header: &adw::HeaderBar) {
    let Some(saved) = PIP.with(|p| p.borrow_mut().end()) else {
        return;
    };
    window.remove_css_class("lanterna-pip");
    header.set_visible(!window.is_fullscreen());
    AUDIO.with(|a| a.borrow_mut().video = Some(saved));
}

/// A video window is the one this window should be.
pub fn audio_primed() -> bool {
    AUDIO.with(|a| {
        let a = a.borrow();
        a.layout == WindowLayout::Full && a.video.is_some()
    })
}

/// Brings the audio window in line with the state of the window: the compact size once it is a
/// normal window (also when full screen or maximized ends), and no maximizing of the compact one
/// (the title bar's double click and the window manager offer it; Windows removes the box and caps
/// the size). A window that was already maximized when audio opened stays so, with the big cover.
pub fn settle_audio(window: &adw::ApplicationWindow, header: &adw::HeaderBar) {
    if !is_compact() || window.is_fullscreen() {
        return;
    }
    let fitted = AUDIO.with(|a| a.borrow().fitted);
    if window.is_maximized() {
        if fitted {
            window.unmaximize();
        }
        return;
    }
    if fitted {
        return;
    }
    let (width, panel, remembered, top) = AUDIO.with(|a| {
        let mut a = a.borrow_mut();
        a.fitted = true;
        a.top = header_height(header);
        (a.width, a.panel, a.panel_height, a.top)
    });
    let monitor = monitor_size(window);
    let width = audio_width(width, monitor.map(|m| m.0));
    let panel = panel.then(|| open_panel_height(remembered, monitor.map(|m| m.1), top));
    let (w, h) = audio_window_size(width, top, panel);
    let lowest = panel.map(|p| p.min(theme::AUDIO_PANEL_MIN_H));
    window.set_size_request(
        theme::AUDIO_WINDOW_MIN_W as i32,
        audio_window_size(width, top, lowest).1,
    );
    window.set_default_size(w, h);
    AUDIO.with(|a| {
        let mut a = a.borrow_mut();
        a.asked = panel.map(|_| h);
        a.settled = panel.is_some() && window.height() == h;
    });
}

/// The window is the compact audio one right now: not full screen, not maximized.
pub fn audio_compact(window: &adw::ApplicationWindow) -> bool {
    is_compact()
        && !window.is_fullscreen()
        && !window.is_maximized()
        && AUDIO.with(|a| a.borrow().fitted)
}

/// Gives the window back as it was before [`enter_audio`] (or before the audio start): same size,
/// maximized again if it was, also when full screen is on (it is what the window returns to).
/// Does nothing when no audio window was made.
pub fn leave_audio(window: &adw::ApplicationWindow, header: &adw::HeaderBar) {
    let Some(saved) = AUDIO.with(|a| {
        let mut a = a.borrow_mut();
        a.layout = WindowLayout::Full;
        a.fitted = false;
        a.asked = None;
        a.settled = false;
        a.video.take()
    }) else {
        return;
    };
    persist_audio_width();
    header.set_decoration_layout(None);
    window.set_size_request(theme::MIN_CLIENT_W, theme::MIN_CLIENT_H);
    window.set_default_size(saved.size.0, saved.size.1);
    if saved.maximized {
        window.maximize();
    }
}

/// Keeps the closed compact window at its fixed height (only the width is adjustable) and
/// remembers the width the user gave it and, with the panel open, the height of the panel. Called
/// when the window's content is given a new size.
pub fn hold_audio_size(window: &adw::ApplicationWindow, header: &adw::HeaderBar) {
    if !audio_compact(window) {
        return;
    }
    let (w, h) = (window.width(), window.height());
    if w <= 0 || h <= 0 {
        return;
    }
    let top = header_height(header);
    AUDIO.with(|a| a.borrow_mut().top = top);
    if let Some(target) = held_height(h, top, audio_panel_open()) {
        window.set_size_request(theme::AUDIO_WINDOW_MIN_W as i32, target);
        window.set_default_size(w, target);
        return;
    }
    note_audio_width(w);
    if !audio_panel_open() || is_tiled(window) {
        return;
    }
    let screen = monitor_size(window).map(|m| m.1);
    AUDIO.with(|a| {
        let mut a = a.borrow_mut();
        if a.asked == Some(h) {
            a.settled = true;
        } else if let Some(height) = user_panel_height(h, top, a.settled, screen) {
            a.panel_height = Some(height);
        }
    });
}

/// The compositor gave the window a shape of its own (snapped to a side of the screen).
fn is_tiled(window: &adw::ApplicationWindow) -> bool {
    window
        .surface()
        .and_downcast::<gtk::gdk::Toplevel>()
        .is_some_and(|t| t.state().contains(gtk::gdk::ToplevelState::TILED))
}

#[cfg(test)]
mod tests;
pub(crate) mod ui;
