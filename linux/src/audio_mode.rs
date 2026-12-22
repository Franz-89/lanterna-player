//! Audio mode: the small player window an audio file gets, and its remembered width.

use crate::pip::{PIP, PipSaved};
use crate::theme;
use crate::window::Initial;
use crate::window::{monitor_size, normal_size};
use adw::prelude::*;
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
        }
    }
}

thread_local! {
    pub(crate) static AUDIO: std::cell::RefCell<AudioState> = std::cell::RefCell::new(AudioState::default());
}

/// Smallest height the header bar has (libadwaita); used until the real one is measured.
pub const HEADER_MIN_H: i32 = 47;
const AUDIO_WIDTH_FILE: &str = "audio-width";

/// The window is the compact audio one (not necessarily at its compact size: it may be full screen).
pub fn is_compact() -> bool {
    AUDIO.with(|a| a.borrow().layout == WindowLayout::Compact)
}

/// Width the compact window opens with: the remembered one (never below the minimum, never wider
/// than `max`, the monitor) or the default.
pub fn audio_width(remembered: Option<u32>, max: Option<i32>) -> u32 {
    let wanted = remembered.unwrap_or(theme::AUDIO_WINDOW_DEFAULT_W);
    let max = max.map_or(u32::MAX, |m| m.max(0) as u32);
    wanted.min(max).max(theme::AUDIO_WINDOW_MIN_W)
}

/// Window size of the compact window of `width`, under a header bar `top` tall.
pub fn audio_window_size(width: u32, top: i32) -> (i32, i32) {
    (width as i32, top + theme::AUDIO_CLIENT_H as i32)
}

/// Reads the remembered width of the compact window (a text file next to the settings).
pub fn load_audio_width(dir: &std::path::Path) -> Option<u32> {
    std::fs::read_to_string(dir.join(AUDIO_WIDTH_FILE))
        .ok()?
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|w| *w >= theme::AUDIO_WINDOW_MIN_W)
}

/// Remembers the width of the compact window.
pub fn save_audio_width(dir: &std::path::Path, width: u32) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let temp = dir.join("audio-width.tmp");
    std::fs::write(&temp, width.to_string())?;
    std::fs::rename(temp, dir.join(AUDIO_WIDTH_FILE))
}

/// Tells where the compact window's width is remembered, and reads it. Called once at start.
pub fn set_audio_dir(dir: &std::path::Path) -> Option<u32> {
    let width = load_audio_width(dir);
    AUDIO.with(|a| {
        let mut a = a.borrow_mut();
        a.dir = Some(dir.to_path_buf());
        a.stored = width;
        a.width = a.width.or(width);
    });
    width
}

/// Writes the compact window's width when it differs from what is stored. Called when the audio
/// window ends and when the application closes.
pub fn persist_audio_width() {
    let (dir, width) = AUDIO.with(|a| {
        let a = a.borrow();
        (a.dir.clone(), a.width.filter(|w| Some(*w) != a.stored))
    });
    if let (Some(dir), Some(width)) = (dir, width) {
        match save_audio_width(&dir, width) {
            Ok(()) => AUDIO.with(|a| a.borrow_mut().stored = Some(width)),
            Err(e) => eprintln!("lanterna: cannot remember the audio window width: {e}"),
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
    let (width, height) = audio_window_size(audio_width(width, monitor.map(|m| m.0)), HEADER_MIN_H);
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
    let (width, top) = AUDIO.with(|a| {
        let mut a = a.borrow_mut();
        a.fitted = true;
        a.top = header_height(header);
        (a.width, a.top)
    });
    let width = audio_width(width, monitor_size(window).map(|m| m.0));
    let (w, h) = audio_window_size(width, top);
    window.set_size_request(theme::AUDIO_WINDOW_MIN_W as i32, h);
    window.set_default_size(w, h);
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

/// Keeps the compact window at its fixed height (only the width is adjustable) and remembers the
/// width the user gave it. Called when the window's content is given a new size.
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
    let (_, target) = audio_window_size(0, top);
    if h != target {
        window.set_size_request(theme::AUDIO_WINDOW_MIN_W as i32, target);
        window.set_default_size(w, target);
    } else {
        note_audio_width(w);
    }
}

#[cfg(test)]
mod tests;
pub(crate) mod ui;
