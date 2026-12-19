//! The application window: the video surface with a transparent header bar laid over it.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, glib};
use lanterna_core::WindowGeometry;
use lanterna_core::settings::WindowSize;

use crate::theme;
use crate::ui::{Empty, Layer, Parts};

pub const APP_TITLE: &str = "Lanterna";

/// Loads the stylesheet for the whole display and forces the dark style.
pub fn setup_style() {
    adw::StyleManager::default().set_color_scheme(adw::ColorScheme::ForceDark);
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let provider = gtk::CssProvider::new();
    provider.load_from_string(&theme::stylesheet());
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

/// Title of a loaded file: the one in its tags when it has one, else its name (what the window
/// shows, and what the media controls show).
pub fn media_title(info: &lanterna_core::MediaInfo) -> String {
    info.title
        .clone()
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| title_for(Some(&gtk::gio::File::for_path(&info.path))))
}

/// Title shown for a file: its name, or the application name when there is none.
pub fn title_for(file: Option<&gtk::gio::File>) -> String {
    file.and_then(|f| f.basename()).map_or_else(
        || APP_TITLE.to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// Size the window opens with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Initial {
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
    /// Taken from the saved settings: the user chose this size, so the first video does not change it.
    pub restored: bool,
}

/// The saved size when it is usable (not below the minimum, not absurdly large), otherwise the
/// default 1280x720, shrunk (same aspect) to 70 % of `screen` when the screen is small: GNOME
/// maximizes new windows that cover most of the screen, which would hide the video-fit size.
pub fn initial_size(saved: Option<&WindowGeometry>, screen: Option<(i32, i32)>) -> Initial {
    const LARGEST: u32 = 16384;
    if let Some(g) = saved
        && (theme::MIN_CLIENT_W as u32..=LARGEST).contains(&g.width)
        && (theme::MIN_CLIENT_H as u32..=LARGEST).contains(&g.height)
    {
        return Initial {
            width: g.width as i32,
            height: g.height as i32,
            maximized: g.maximized,
            restored: true,
        };
    }
    let (mut width, mut height) = (theme::DEFAULT_CLIENT_W, theme::DEFAULT_CLIENT_H);
    if let Some(screen) = screen
        && screen.0 > 0
        && screen.1 > 0
    {
        let k = (screen.0 as f32 * theme::FIT_FRACTION / width as f32)
            .min(screen.1 as f32 * theme::FIT_FRACTION / height as f32)
            .min(1.0);
        width = ((width as f32 * k).round() as i32).max(theme::MIN_CLIENT_W);
        height = ((height as f32 * k).round() as i32).max(theme::MIN_CLIENT_H);
    }
    Initial {
        width,
        height,
        maximized: false,
        restored: false,
    }
}

/// Size of the first monitor, in logical pixels (the window does not exist yet, so the monitor it
/// will open on is not known).
pub fn first_monitor_size() -> Option<(i32, i32)> {
    let monitor = gdk::Display::default()?
        .monitors()
        .item(0)?
        .downcast::<gdk::Monitor>()
        .ok()?;
    let g = monitor.geometry();
    Some((g.width(), g.height()))
}

/// What to store for a window of `size` (the size it has when not maximized). Wayland does not let
/// an app read or set where its window is, so the position is always 0, 0 and ignored on restore.
pub fn geometry_to_save(size: (i32, i32), maximized: bool) -> WindowGeometry {
    WindowGeometry {
        x: 0,
        y: 0,
        width: size.0.max(1) as u32,
        height: size.1.max(1) as u32,
        maximized,
    }
}

/// Window geometry to remember, read when the window closes. In Picture-in-Picture it is the window
/// from before (the compact one is never persisted).
pub fn capture_geometry(window: &adw::ApplicationWindow) -> WindowGeometry {
    // The default size is the last size of the window while it was neither maximized nor fullscreen.
    // The compact windows (Picture-in-Picture, audio) are never persisted: the video window is.
    let (size, maximized) = PIP
        .with(|p| p.borrow().saved_geometry())
        .or_else(|| AUDIO.with(|a| a.borrow().video.map(|v| (v.size, v.maximized))))
        .unwrap_or_else(|| (window.default_size(), window.is_maximized()));
    geometry_to_save(size, maximized)
}

/// Height the compact window never goes below.
pub const PIP_MIN_H: i32 = 120;
/// How often, and for how many tries, to wait for the compositor to leave maximized / full screen.
const PIP_SETTLE_STEP: std::time::Duration = std::time::Duration::from_millis(40);
const PIP_SETTLE_TRIES: u32 = 75;
const PIP_STABLE_TICKS: u32 = 8;
/// Largest share of the monitor height a tall (portrait) compact window takes.
const PIP_MAX_SCREEN_H: f32 = 0.8;

/// Size of the compact window for a video of `aspect` (width / height): `width` wide (never below
/// the minimum), as tall as the aspect says, but never taller than `max_h` (the width shrinks then,
/// down to the minimum width).
pub fn pip_size(aspect: f32, width: i32, max_h: Option<i32>) -> (i32, i32) {
    let aspect = aspect.clamp(0.25, 4.0);
    let min_w = theme::PIP_MIN_W as i32;
    let mut w = width.max(min_w);
    let mut h = (w as f32 / aspect).round() as i32;
    if let Some(max_h) = max_h
        && h > max_h
    {
        w = ((max_h as f32 * aspect).round() as i32).max(min_w);
        h = (w as f32 / aspect).round() as i32;
    }
    (w, h.max(PIP_MIN_H))
}

/// What Picture-in-Picture remembers of the window it replaced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PipSaved {
    size: (i32, i32),
    maximized: bool,
}

/// Picture-in-Picture state of the window. The compact window is only a size and a missing header:
/// Wayland gives an app no say over where its window is or whether it stays on top.
#[derive(Debug, Default)]
struct PipState {
    saved: Option<PipSaved>,
    /// Counts the sessions: a size settling that belongs to an earlier one stops.
    session: u32,
    /// Aspect the compact window was last fitted to.
    aspect: f32,
}

impl PipState {
    /// Starts PiP from a window of `size` (its size when not maximized). False when already on.
    fn begin(&mut self, size: (i32, i32), maximized: bool) -> bool {
        if self.saved.is_some() {
            return false;
        }
        self.saved = Some(PipSaved { size, maximized });
        self.session += 1;
        true
    }

    /// Ends PiP: what to give the window back.
    fn end(&mut self) -> Option<PipSaved> {
        self.session += 1;
        self.saved.take()
    }

    fn saved_geometry(&self) -> Option<((i32, i32), bool)> {
        self.saved.map(|s| (s.size, s.maximized))
    }
}

thread_local! {
    static PIP: std::cell::RefCell<PipState> = std::cell::RefCell::new(PipState::default());
}

thread_local! {
    /// The sizing of the window, for the parts that end a state of it (Picture-in-Picture).
    static SIZING: std::cell::RefCell<std::rc::Weak<Sizing>> = const { std::cell::RefCell::new(std::rc::Weak::new()) };
}

/// The window is the compact Picture-in-Picture one.
pub fn is_pip() -> bool {
    PIP.with(|p| p.borrow().saved.is_some())
}

/// Switches `window` to the compact one for a video of `aspect`: leaves full screen and maximized,
/// hides the header bar and takes the compact size. The window it replaces is kept for [`leave_pip`].
pub fn enter_pip(window: &adw::ApplicationWindow, header: &adw::HeaderBar, aspect: f32) {
    let normal = if window.is_maximized() || window.is_fullscreen() {
        window.default_size()
    } else {
        normal_size(window)
    };
    if !PIP.with(|p| p.borrow_mut().begin(normal, window.is_maximized())) {
        return;
    }
    PIP.with(|p| p.borrow_mut().aspect = aspect);
    window.add_css_class("lanterna-pip");
    header.set_visible(false);
    window.set_size_request(theme::PIP_MIN_W as i32, PIP_MIN_H);
    window.unfullscreen();
    window.unmaximize();
    let (w, h) = pip_size(
        aspect,
        theme::PIP_W as i32,
        monitor_size(window).map(|m| (m.1 as f32 * PIP_MAX_SCREEN_H) as i32),
    );
    window.set_default_size(w, h);
    if window.is_maximized() || window.is_fullscreen() {
        // The compositor answers the two requests above later, and may bring back the size the
        // window had before (its answer can arrive after our request): ask for the compact size
        // until the window has kept it for a few ticks.
        let window = window.clone();
        let session = PIP.with(|p| p.borrow().session);
        let (mut tries, mut stable) = (0, 0);
        glib::timeout_add_local(PIP_SETTLE_STEP, move || {
            tries += 1;
            // Stops with the session it belongs to (left, or entered again) and after a while.
            if PIP.with(|p| p.borrow().session) != session || tries > PIP_SETTLE_TRIES {
                return glib::ControlFlow::Break;
            }
            if window.is_maximized() || window.is_fullscreen() {
                return glib::ControlFlow::Continue;
            }
            if (window.width(), window.height()) == (w, h) {
                stable += 1;
                // Kept for a few ticks: the late answer of the compositor did not undo it.
                if stable >= PIP_STABLE_TICKS {
                    glib::ControlFlow::Break
                } else {
                    glib::ControlFlow::Continue
                }
            } else if stable > 0 {
                // It had the compact size and now has another: the user resized it. Leave it.
                glib::ControlFlow::Break
            } else {
                window.set_default_size(w, h);
                glib::ControlFlow::Continue
            }
        });
    }
}

/// Gives the window back as it was before [`enter_pip`]: same size, maximized again if it was.
pub fn leave_pip(window: &adw::ApplicationWindow, header: &adw::HeaderBar) {
    let Some(saved) = PIP.with(|p| p.borrow_mut().end()) else {
        return;
    };
    window.remove_css_class("lanterna-pip");
    header.set_visible(!window.is_fullscreen());
    window.set_size_request(theme::MIN_CLIENT_W, theme::MIN_CLIENT_H);
    window.set_default_size(saved.size.0, saved.size.1);
    if saved.maximized {
        window.maximize();
    } else if let Some(sizing) = SIZING.with(|s| s.borrow().upgrade()) {
        sizing.pip_left(window);
    }
}

/// The video changed shape while in Picture-in-Picture: keeps the width, follows the aspect.
pub fn refit_pip(window: &adw::ApplicationWindow, aspect: f32) {
    // Only when the shape changed: a file of the same shape leaves the window as the user has it.
    let changed = PIP.with(|p| {
        let mut p = p.borrow_mut();
        let changed = (p.aspect - aspect).abs() > 0.001;
        p.aspect = aspect;
        changed
    });
    if !changed {
        return;
    }
    let width = window.width().max(theme::PIP_MIN_W as i32);
    let (w, h) = pip_size(
        aspect,
        width,
        monitor_size(window).map(|m| (m.1 as f32 * PIP_MAX_SCREEN_H) as i32),
    );
    window.set_default_size(w, h);
}

// ---------------------------------------------------------------------------------- audio window

/// Audio window state: the small player window an audio file gets (see `docs/linux-app-spec.md`).
/// Like Picture-in-Picture it is the same window with another size; the video window it replaced
/// is kept to be given back. Wayland gives an app no say over where its window is, so it stays
/// where the compositor has it.
#[derive(Debug, Default)]
struct AudioState {
    active: bool,
    /// The video window to give back when a video is opened (and what is saved at close).
    video: Option<PipSaved>,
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

thread_local! {
    static AUDIO: std::cell::RefCell<AudioState> = std::cell::RefCell::new(AudioState::default());
}

/// Smallest height the header bar has (libadwaita); used until the real one is measured.
pub const HEADER_MIN_H: i32 = 47;
const AUDIO_WIDTH_FILE: &str = "audio-width";

/// The window is the compact audio one (not necessarily at its compact size: it may be full screen).
pub fn is_audio() -> bool {
    AUDIO.with(|a| a.borrow().active)
}

/// Width the compact window opens with: the remembered one (never below the minimum, never wider
/// than `max`, the monitor) or the default.
pub fn audio_width(remembered: Option<u32>, max: Option<i32>) -> u32 {
    let wanted = remembered.unwrap_or(theme::AUDIO_CLIENT_W);
    let max = max.map_or(u32::MAX, |m| m.max(0) as u32);
    wanted.min(max).max(theme::AUDIO_MIN_W)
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
        .filter(|w| *w >= theme::AUDIO_MIN_W)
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
    if width >= theme::AUDIO_MIN_W as i32 {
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
    if AUDIO.with(|a| a.borrow().active) {
        return;
    }
    let (size, maximized) = if window.is_maximized() || window.is_fullscreen() {
        (window.default_size(), window.is_maximized())
    } else {
        (normal_size(window), false)
    };
    AUDIO.with(|a| {
        let mut a = a.borrow_mut();
        a.active = true;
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
        !a.active && a.video.is_some()
    })
}

/// Brings the audio window in line with the state of the window: the compact size once it is a
/// normal window (also when full screen or maximized ends), and no maximizing of the compact one
/// (the title bar's double click and the window manager offer it; Windows removes the box and caps
/// the size). A window that was already maximized when audio opened stays so, with the big cover.
pub fn settle_audio(window: &adw::ApplicationWindow, header: &adw::HeaderBar) {
    if !is_audio() || window.is_fullscreen() {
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
    window.set_size_request(theme::AUDIO_MIN_W as i32, h);
    window.set_default_size(w, h);
}

/// The window is the compact audio one right now: not full screen, not maximized.
pub fn audio_compact(window: &adw::ApplicationWindow) -> bool {
    is_audio()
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
        a.active = false;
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
        window.set_size_request(theme::AUDIO_MIN_W as i32, target);
        window.set_default_size(w, target);
    } else {
        note_audio_width(w);
    }
}

/// Client size that shows a video of `video` pixels at `fraction` of the available area, keeping
/// its aspect ratio. `available` is the largest size the screen allows.
pub fn fit_client_size(
    video: (u32, u32),
    available: (i32, i32),
    fraction: f32,
    min: (i32, i32),
) -> (i32, i32) {
    let (vw, vh) = (video.0.max(1) as f32, video.1.max(1) as f32);
    let k = ((available.0 as f32 * fraction) / vw).min((available.1 as f32 * fraction) / vh);
    let mut w = (vw * k).round() as i32;
    let mut h = (vh * k).round() as i32;
    // Very small windows: raise to the minimum on the limiting side while keeping the aspect.
    if w < min.0 || h < min.1 {
        let up = (min.0 as f32 / vw).max(min.1 as f32 / vh);
        w = (vw * up).round() as i32;
        h = (vh * up).round() as i32;
    }
    (w.min(available.0.max(1)), h.min(available.1.max(1)))
}

/// Scale of a window-size choice in logical pixels per video pixel, or `None` for Custom (the window
/// stays as the user left it). Original is one video pixel per physical screen pixel, so it is
/// `1 / device_scale` logical pixels (a 1080p video takes 960 logical pixels on a 200 % screen).
pub fn size_scale(mode: WindowSize, device_scale: f64) -> Option<f64> {
    let physical = match mode {
        WindowSize::Half => 0.5,
        WindowSize::Original => 1.0,
        WindowSize::Double => 2.0,
        WindowSize::Custom => return None,
    };
    Some(physical / sane_scale(device_scale))
}

fn sane_scale(device_scale: f64) -> f64 {
    if device_scale.is_finite() && device_scale > 0.0 {
        device_scale
    } else {
        1.0
    }
}

/// The whole logical size whose buffer (`size * device_scale`, rounded) is nearest to the `exact`
/// logical size's: on a 150 % screen 1067 logical would give 1601 device pixels for a 1600 px
/// video, so 1066 (1599) is taken instead, and sizes with an exact mapping (1920 -> 1280) keep it.
fn snap_to_device(exact: f64, device_scale: f64) -> i32 {
    let wanted = (exact * device_scale).round();
    let low = (wanted / device_scale).floor();
    let miss = |logical: f64| ((logical * device_scale).round() - wanted).abs();
    let best = if miss(low + 1.0) < miss(low) {
        low + 1.0
    } else {
        low
    };
    best as i32
}

/// Scales video pixels to window pixels, subject to the minimum size and the available area. The
/// area takes precedence if the minimum cannot fit at the video's aspect ratio. `device_scale` is
/// the screen's scale factor: the size is a whole number of logical pixels that comes closest to a
/// whole number of device pixels.
pub fn scaled_client_size(
    video: (u32, u32),
    scale: f64,
    device_scale: f64,
    available: (i32, i32),
    min: (i32, i32),
) -> (i32, i32) {
    let device_scale = sane_scale(device_scale);
    let (vw, vh) = (f64::from(video.0.max(1)), f64::from(video.1.max(1)));
    let (aw, ah) = (available.0.max(0), available.1.max(0));
    let minimum = (f64::from(min.0) / vw).max(f64::from(min.1) / vh);
    let maximum = (f64::from(aw) / vw).min(f64::from(ah) / vh);
    let limited = scale.max(minimum).min(maximum);
    if (limited - scale).abs() > f64::EPSILON {
        // Held by the minimum or the area: the nearest whole logical size, not device-exact.
        return ((vw * limited).round() as i32, (vh * limited).round() as i32);
    }
    (
        snap_to_device(vw * limited, device_scale).min(aw.max(1)),
        snap_to_device(vh * limited, device_scale).min(ah.max(1)),
    )
}

type Size = (i32, i32);

thread_local! {
    /// A size asked of the normal window that it may not have taken yet: (size when asked, size asked).
    static PENDING: Cell<Option<(Size, Size)>> = const { Cell::new(None) };
}

/// Size of the normal (not maximized, not full screen) window, counting a resize that was asked
/// but not yet allocated: Picture-in-Picture and the audio window give this size back.
fn normal_size(window: &adw::ApplicationWindow) -> (i32, i32) {
    let current = (window.width(), window.height());
    match PENDING.get() {
        Some((from, asked)) if from == current => asked,
        _ => current,
    }
}

/// Longest the video is kept hidden while the window takes a new size.
const HOLD_LIMIT: std::time::Duration = std::time::Duration::from_millis(100);

/// Sizes the window to each video that loads, following the "Window size" setting.
pub struct Sizing {
    /// Window size at its first paint; a different size later means the user resized it.
    at_first_paint: Cell<Option<(i32, i32)>>,
    /// A size was restored from the last run: the user's own.
    restored: bool,
    /// The size last asked by the sizing itself.
    last_asked: Cell<Option<(i32, i32)>>,
    /// The user has given the window a shape of their own: Custom leaves it.
    user_shaped: Cell<bool>,
    /// What the open file shows, as the displayed picture (aspect and rotation applied).
    video: Cell<Option<(u32, u32)>>,
    mode: Cell<WindowSize>,
    /// A fit was due while the window was maximized or full screen: it runs when that ends.
    deferred: Cell<bool>,
    /// Largest window the compositor says it can show, as last reported.
    bounds: Cell<Option<(i32, i32)>>,
    widget: gtk::Widget,
    /// Counts the holds of the video: a late release belongs to its own.
    hold: Rc<Cell<u32>>,
}

impl Sizing {
    /// A file loaded: sizes the window for it. `video` is the displayed size in pixels (0 for a
    /// file without video).
    pub fn load(&self, window: &adw::ApplicationWindow, video: (u32, u32), mode: WindowSize) {
        self.video.set(Some(video).filter(|v| v.0 > 0 && v.1 > 0));
        self.mode.set(mode);
        self.apply(window);
    }

    /// The picture was turned: the open video is sized again for its new shape, as for a new file.
    /// A window the user sized themselves (Custom) keeps its size, as on Windows.
    pub fn rotated(&self, window: &adw::ApplicationWindow, video: (u32, u32), mode: WindowSize) {
        self.video.set(Some(video).filter(|v| v.0 > 0 && v.1 > 0));
        self.mode.set(mode);
        if mode == WindowSize::Custom {
            // The window stays as it is, and no earlier fit is left waiting for a normal window.
            self.deferred.set(false);
        } else {
            self.apply(window);
        }
    }

    /// Picture-in-Picture ended: a fit that waited for the normal window runs now (unless the
    /// window comes back maximized, which runs it when that ends).
    fn pip_left(&self, window: &adw::ApplicationWindow) {
        if self.mode.get() == WindowSize::Custom {
            // Custom leaves the window as it is; judging it now would take the compact size that
            // GTK has not yet replaced for a resize by the user.
            self.deferred.set(false);
        } else if self.deferred.get() {
            self.apply(window);
        }
    }

    /// The setting changed: the open video is sized again (a file already open keeps its own size
    /// until then).
    pub fn mode_changed(&self, window: &adw::ApplicationWindow, mode: WindowSize) {
        if self.mode.replace(mode) == mode {
            return;
        }
        if mode == WindowSize::Custom {
            // Custom leaves the window as it is and drops a fit that was waiting.
            self.deferred.set(false);
        } else {
            self.apply(window);
        }
    }

    /// Resizes `window` for the open video. Half, Original and Double apply every time; Custom fits
    /// to 70 % of the monitor until the user has shaped the window. Nothing happens for a
    /// Picture-in-Picture or audio window or a file without video; a maximized or full screen
    /// window is sized when it returns to normal.
    ///
    /// GTK 4 cannot move a window, so only the size changes; the compositor decides where the
    /// window sits. Keeping the window centre would need a position the toolkit does not offer.
    fn apply(&self, window: &adw::ApplicationWindow) {
        let Some(video) = self.video.get() else {
            self.deferred.set(false);
            return;
        };
        if is_pip() {
            // The new shape is used when the normal window is back.
            self.deferred.set(true);
            return;
        }
        if is_audio() {
            self.deferred.set(false);
            return;
        }
        if window.is_maximized() || window.is_fullscreen() {
            self.deferred.set(true);
            log_size(format_args!("deferred until the window is normal"));
            return;
        }
        self.deferred.set(false);
        let min = (theme::MIN_CLIENT_W, theme::MIN_CLIENT_H);
        let device_scale = sane_scale(window.surface().map_or(1.0, |s| s.scale()));
        let target = match size_scale(self.mode.get(), device_scale) {
            None => {
                if self.shaped_by_user(window) {
                    return;
                }
                let Some(area) = monitor_size(window) else {
                    return;
                };
                fit_client_size(video, area, theme::FIT_FRACTION, min)
            }
            Some(scale) => {
                let Some(area) = self.work_area(window) else {
                    return;
                };
                let target = scaled_client_size(video, scale, device_scale, area, min);
                log_size(format_args!(
                    "{}x{} for video {}x{} (scale {scale}, device scale {device_scale}, area {}x{})",
                    target.0, target.1, video.0, video.1, area.0, area.1
                ));
                target
            }
        };
        self.request(window, target);
    }

    /// The user has resized the window, or a size saved from an earlier run is in place.
    fn shaped_by_user(&self, window: &adw::ApplicationWindow) -> bool {
        if self.user_shaped.get() || self.restored {
            return true;
        }
        let current = (window.width(), window.height());
        let ours = [self.at_first_paint.get(), self.last_asked.get()];
        // Before the first paint nothing is known: the window is as it was built.
        let known = ours.iter().flatten().any(|size| *size == current);
        if self.at_first_paint.get().is_some() && !known {
            self.user_shaped.set(true);
        }
        self.user_shaped.get()
    }

    /// Asks for `target`; the video stays hidden until the window has it (or a moment has passed),
    /// so no frame shows at the old size.
    fn request(&self, window: &adw::ApplicationWindow, target: (i32, i32)) {
        // GTK cannot give the window less than its minimum: asking for it would wait for nothing.
        let target = (
            target.0.max(theme::MIN_CLIENT_W),
            target.1.max(theme::MIN_CLIENT_H),
        );
        let current = (window.width(), window.height());
        log_size(format_args!(
            "asking {}x{} (window is {}x{})",
            target.0, target.1, current.0, current.1
        ));
        self.last_asked.set(Some(target));
        if target == current {
            return;
        }
        PENDING.set(Some((current, target)));
        let hold = self.hold.get().wrapping_add(1);
        self.hold.set(hold);
        self.widget.set_opacity(0.0);
        window.set_default_size(target.0, target.1);
        let (window, widget) = (window.clone(), self.widget.clone());
        let current_hold = self.hold.clone();
        // Only the latest request shows the video again.
        let release = {
            let current_hold = current_hold.clone();
            move |hold_now: u32| {
                if current_hold.get() == hold_now {
                    widget.set_opacity(1.0);
                }
            }
        };
        let early = release.clone();
        let deadline = std::time::Instant::now() + HOLD_LIMIT;
        window.add_tick_callback(move |window, _| {
            // Past the moment the video is shown anyway the watch has no purpose.
            if current_hold.get() != hold || std::time::Instant::now() >= deadline {
                return glib::ControlFlow::Break;
            }
            if (window.width(), window.height()) == target {
                log_size(format_args!("allocated {}x{}", target.0, target.1));
                early(hold);
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
        glib::timeout_add_local_once(HOLD_LIMIT, move || release(hold));
    }

    /// What a window may take of its monitor, in logical pixels: what the compositor reports, or
    /// the monitor less a margin for panels and frame when it reports nothing usable.
    fn work_area(&self, window: &adw::ApplicationWindow) -> Option<(i32, i32)> {
        let monitor = monitor_size(window)?;
        log_size(format_args!(
            "monitor {}x{}, compositor bounds {:?}",
            monitor.0,
            monitor.1,
            self.bounds.get()
        ));
        if let Some(bounds) = self.bounds.get()
            && bounds.0 > 0
            && bounds.1 > 0
            && bounds.0 <= monitor.0
            && bounds.1 <= monitor.1
        {
            return Some(bounds);
        }
        Some((
            (monitor.0 - theme::WORK_MARGIN_W).max(1),
            (monitor.1 - theme::WORK_MARGIN_H).max(1),
        ))
    }
}

/// Prints what the sizing decided when `LANTERNA_LOG_SIZE` is set (used to check it on a real screen).
fn log_size(message: std::fmt::Arguments) {
    if std::env::var_os("LANTERNA_LOG_SIZE").is_some() {
        eprintln!("lanterna: window size: {message}");
    }
}

/// Size of the monitor the window is on, in logical pixels.
fn monitor_size(window: &adw::ApplicationWindow) -> Option<(i32, i32)> {
    let surface = window.surface()?;
    let monitor = surface.display().monitor_at_surface(&surface)?;
    let g = monitor.geometry();
    Some((g.width(), g.height()))
}

/// Creates and presents the window around `video`. `on_first_paint` runs once, right after the
/// window's first frame has been painted; the video is added to the window just after it. The
/// returned parts are what the controls attach to.
pub fn build(
    app: &adw::Application,
    title: &str,
    video: &impl IsA<gtk::Widget>,
    initial: Initial,
    has_file: bool,
    on_first_paint: impl Fn() + 'static,
) -> (adw::ApplicationWindow, Rc<Sizing>, Parts) {
    let header = adw::HeaderBar::new();
    header.add_css_class("lanterna-header");
    header.set_valign(gtk::Align::Start);

    // The video surface joins the window only after the first paint: realizing it makes GTK build
    // its GL pipeline and draw a first GL frame, which in the VM kept the first paint waiting for
    // more than half a second. A black window shows meanwhile.
    let video: gtk::Widget = video.clone().upcast();
    let overlay = gtk::Overlay::new();
    // The controls layer goes under the header bar, which fades with it.
    // The empty state (no file yet) is under the controls layer, which draws its error messages.
    let empty = Empty::new();
    empty.set_shown(!has_file);
    overlay.add_overlay(&empty);
    let layer = Layer::new();
    overlay.add_overlay(&layer);
    overlay.add_overlay(&header);

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title(title)
        .default_width(initial.width)
        .default_height(initial.height)
        .maximized(initial.maximized)
        .content(&overlay)
        .build();
    // A music file starts as the compact window: its own minimum, not the video one.
    if audio_primed() {
        window.set_size_request(
            theme::AUDIO_MIN_W as i32,
            audio_window_size(0, HEADER_MIN_H).1,
        );
    } else {
        window.set_size_request(theme::MIN_CLIENT_W, theme::MIN_CLIENT_H);
    }
    window.add_css_class("lanterna");
    let sizing = Rc::new(Sizing {
        at_first_paint: Cell::new(None),
        restored: initial.restored,
        last_asked: Cell::new(None),
        user_shaped: Cell::new(false),
        video: Cell::new(None),
        mode: Cell::new(WindowSize::default()),
        deferred: Cell::new(false),
        bounds: Cell::new(None),
        widget: video.clone(),
        hold: Rc::new(Cell::new(0)),
    });
    SIZING.with(|s| *s.borrow_mut() = Rc::downgrade(&sizing));
    // The compositor's own idea of the largest window, for the sizing.
    window.connect_realize({
        let sizing = Rc::downgrade(&sizing);
        move |window| {
            if let Some(toplevel) = window.surface().and_downcast::<gdk::Toplevel>() {
                let sizing = sizing.clone();
                toplevel.connect_compute_size(move |_, size| {
                    if let Some(sizing) = sizing.upgrade() {
                        let bounds = size.bounds();
                        sizing
                            .bounds
                            .set(Some(bounds).filter(|b| b.0 > 0 && b.1 > 0));
                    }
                });
            }
        }
    });
    // A fit that waited for the window to be normal runs once it is.
    let when_normal = |sizing: &Rc<Sizing>| {
        let sizing = Rc::downgrade(sizing);
        move |window: &adw::ApplicationWindow| {
            if let Some(sizing) = sizing.upgrade()
                && sizing.deferred.get()
                && !window.is_maximized()
                && !window.is_fullscreen()
            {
                let window = window.clone();
                // After the compositor's own answer to the change of state.
                glib::idle_add_local_once(move || sizing.apply(&window));
            }
        }
    };
    window.connect_fullscreened_notify(when_normal(&sizing));
    window.connect_maximized_notify(when_normal(&sizing));
    setup_fullscreen(&window, &header, &overlay);

    let fired = Rc::new(Cell::new(false));
    let on_first_paint = Rc::new(on_first_paint);
    let attach_overlay = overlay.clone();
    let reveal_empty = empty.clone();
    let paint_sizing = sizing.clone();
    window.connect_map(move |window| {
        let Some(clock) = window.frame_clock() else {
            return;
        };
        let (window, sizing) = (window.clone(), paint_sizing.clone());
        let (fired, on_first_paint) = (fired.clone(), on_first_paint.clone());
        let (overlay, video) = (attach_overlay.clone(), video.clone());
        let empty = reveal_empty.clone();
        clock.connect_after_paint(move |_| {
            if !fired.replace(true) {
                // Defer so the handler is not running inside the frame clock's own dispatch.
                let on_first_paint = on_first_paint.clone();
                let (overlay, video) = (overlay.clone(), video.clone());
                let empty = empty.clone();
                let (window, sizing) = (window.clone(), sizing.clone());
                glib::idle_add_local_once(move || {
                    sizing
                        .at_first_paint
                        .set(Some((window.width(), window.height())));
                    on_first_paint();
                    overlay.set_child(Some(&video));
                    empty.reveal();
                });
            }
        });
    });
    window.present();
    (
        window,
        sizing,
        Parts {
            overlay,
            header,
            layer,
            empty,
        },
    )
}

/// Fullscreen as on Windows: a double click on the video toggles it (the keys are in the input map)
/// and the header bar is hidden while fullscreen.
fn setup_fullscreen(
    window: &adw::ApplicationWindow,
    header: &adw::HeaderBar,
    surface: &gtk::Overlay,
) {
    let toggle = |window: &adw::ApplicationWindow| {
        if window.is_fullscreen() {
            window.unfullscreen();
        } else {
            window.fullscreen();
        }
    };

    let clicks = gtk::GestureClick::new();
    clicks.set_button(gdk::BUTTON_PRIMARY);
    clicks.connect_pressed({
        let window = window.downgrade();
        move |_, presses, _, _| {
            if presses == 2
                && let Some(window) = window.upgrade()
            {
                if is_pip() {
                    // As on Windows, a double click on the compact window brings the big one back.
                    let _ = gtk::prelude::WidgetExt::activate_action(&window, "player.pip", None);
                } else {
                    toggle(&window);
                }
            }
        }
    });
    surface.add_controller(clicks);

    window.connect_fullscreened_notify({
        let header = header.clone();
        move |window| header.set_visible(!window.is_fullscreen() && !is_pip())
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: (i32, i32) = (480, 270);

    #[test]
    fn fits_a_video_to_seventy_percent() {
        // 1080p on a 1920x1080 monitor: 70 % of each side.
        assert_eq!(
            fit_client_size((1920, 1080), (1920, 1080), 0.7, MIN),
            (1344, 756)
        );
        // Portrait video: 425 wide would be under the minimum, so it is raised to 480 (as on Windows).
        assert_eq!(
            fit_client_size((1080, 1920), (1920, 1080), 0.7, MIN),
            (480, 853)
        );
        // Ultra wide video: limited by the width.
        assert_eq!(
            fit_client_size((2560, 1080), (1920, 1080), 0.7, MIN),
            (1344, 567)
        );
    }

    #[test]
    fn small_video_is_not_enlarged_beyond_the_screen_share_but_not_below_the_minimum() {
        // A 320x180 clip still opens at 70 % of the screen (the fit scales up).
        assert_eq!(
            fit_client_size((320, 180), (1920, 1080), 0.7, MIN),
            (1344, 756)
        );
        // A tiny screen: raised to the minimum on the limiting side, then capped by the screen.
        assert_eq!(
            fit_client_size((1920, 1080), (600, 340), 0.7, MIN),
            (480, 270)
        );
        assert_eq!(
            fit_client_size((1920, 1080), (400, 200), 0.7, MIN),
            (400, 200)
        );
    }

    #[test]
    fn scaled_video_fits_with_its_aspect_ratio() {
        let min = (480, 270);
        assert_eq!(
            scaled_client_size((3840, 2160), 1.0, 1.0, (1920, 1040), min),
            (1849, 1040)
        );
        assert_eq!(
            scaled_client_size((1920, 1080), 2.0, 1.0, (1920, 1080), min),
            (1920, 1080)
        );
        assert_eq!(
            scaled_client_size((1920, 1080), 2.0, 1.0, (1700, 1040), min),
            (1700, 956)
        );
        assert_eq!(
            scaled_client_size((640, 360), 0.5, 1.0, (400, 250), min),
            (400, 225)
        );
        // Never below the minimum window, whatever the scale.
        assert_eq!(
            scaled_client_size((640, 360), 0.5, 1.0, (2560, 1400), min),
            min
        );
        assert_eq!(
            scaled_client_size((640, 480), 0.5, 1.0, (2560, 1400), min),
            (480, 360)
        );
    }

    #[test]
    fn original_is_one_video_pixel_per_physical_pixel() {
        assert_eq!(size_scale(WindowSize::Original, 1.0), Some(1.0));
        assert_eq!(size_scale(WindowSize::Half, 1.0), Some(0.5));
        assert_eq!(size_scale(WindowSize::Double, 1.0), Some(2.0));
        // 200 % screen: a 1080p video is 960x540 logical pixels (1920x1080 physical).
        let min = (480, 270);
        let scale = size_scale(WindowSize::Original, 2.0).unwrap();
        assert_eq!(
            scaled_client_size((1920, 1080), scale, 2.0, (3000, 2000), min),
            (960, 540)
        );
        // Fractional scale.
        let scale = size_scale(WindowSize::Original, 1.5).unwrap();
        assert_eq!(
            scaled_client_size((1920, 1080), scale, 1.5, (3000, 2000), min),
            (1280, 720)
        );
        // 150 % screen: 1600 px has no exact logical size; the nearer device size is chosen
        // (1599, not 1601), and sizes that map exactly keep it.
        assert_eq!(
            scaled_client_size((1600, 900), scale, 1.5, (3000, 2000), min),
            (1066, 600)
        );
        assert_eq!(
            scaled_client_size((1200, 675), scale, 1.5, (3000, 2000), min),
            (800, 450)
        );
        // Custom keeps the window; a bad device scale counts as 1.
        assert_eq!(size_scale(WindowSize::Custom, 1.0), None);
        assert_eq!(size_scale(WindowSize::Double, 0.0), Some(2.0));
    }

    #[test]
    fn uses_the_saved_size_when_usable() {
        let saved = WindowGeometry {
            x: 0,
            y: 0,
            width: 800,
            height: 450,
            maximized: true,
        };
        assert_eq!(
            initial_size(Some(&saved), None),
            Initial {
                width: 800,
                height: 450,
                maximized: true,
                restored: true
            }
        );
        let default = Initial {
            width: 1280,
            height: 720,
            maximized: false,
            restored: false,
        };
        assert_eq!(initial_size(None, None), default);
        // Below the minimum, or absurd: ignored.
        assert_eq!(
            initial_size(
                Some(&WindowGeometry {
                    width: 479,
                    ..saved
                }),
                None
            ),
            default
        );
        assert_eq!(
            initial_size(
                Some(&WindowGeometry {
                    height: 269,
                    ..saved
                }),
                None
            ),
            default
        );
        assert_eq!(
            initial_size(
                Some(&WindowGeometry {
                    width: 100_000,
                    ..saved
                }),
                None
            ),
            default
        );
        assert!(
            initial_size(
                Some(&WindowGeometry {
                    width: 480,
                    height: 270,
                    ..saved
                }),
                None
            )
            .restored
        );
        // A small screen shrinks the default, keeping 16:9; a big one leaves it alone.
        let small = initial_size(None, Some((1280, 800)));
        assert_eq!(
            (small.width, small.height, small.restored),
            (896, 504, false)
        );
        assert_eq!(initial_size(None, Some((3840, 2160))), default);
    }

    #[test]
    fn pip_is_400_wide_at_the_video_aspect() {
        assert_eq!(pip_size(16.0 / 9.0, 400, None), (400, 225));
        assert_eq!(pip_size(4.0 / 3.0, 400, None), (400, 300));
        assert_eq!(pip_size(1.0, 400, None), (400, 400));
    }

    #[test]
    fn pip_width_never_goes_below_the_minimum() {
        assert_eq!(pip_size(16.0 / 9.0, 100, None), (240, 135));
        assert_eq!(pip_size(16.0 / 9.0, 240, None), (240, 135));
    }

    #[test]
    fn portrait_pip_is_tall_but_fits_the_screen() {
        assert_eq!(pip_size(9.0 / 16.0, 400, None), (400, 711));
        // Capped to 864 px (80 % of 1080): still the same aspect, narrower.
        let (w, h) = pip_size(9.0 / 16.0, 400, Some(500));
        assert_eq!((w, h), (281, 500));
        // The cap never pushes the width below the minimum.
        let (w, _) = pip_size(9.0 / 16.0, 400, Some(100));
        assert_eq!(w, 240);
    }

    #[test]
    fn absurd_aspects_are_clamped() {
        // Very wide videos keep a usable height (the picture is letterboxed).
        assert_eq!(pip_size(100.0, 400, None), (400, PIP_MIN_H));
        assert_eq!(pip_size(4.0, 400, None), (400, PIP_MIN_H));
        assert_eq!(pip_size(0.0, 400, None), (400, 1600));
    }

    #[test]
    fn pip_remembers_the_normal_window_and_gives_it_back() {
        let mut pip = PipState::default();
        assert!(pip.saved_geometry().is_none());
        assert!(pip.begin((1280, 720), true));
        // A second enter changes nothing.
        assert!(!pip.begin((400, 225), false));
        // While on, the geometry to save is the normal one, never the compact one.
        assert_eq!(pip.saved_geometry(), Some(((1280, 720), true)));
        let back = pip.end().unwrap();
        assert_eq!((back.size, back.maximized), ((1280, 720), true));
        assert!(pip.saved_geometry().is_none());
        assert!(pip.end().is_none());
        assert!(pip.begin((900, 500), false));
        assert_eq!(pip.end().unwrap().size, (900, 500));
    }

    #[test]
    fn each_pip_session_has_its_own_number() {
        let mut pip = PipState::default();
        let before = pip.session;
        pip.begin((900, 500), false);
        let during = pip.session;
        pip.end();
        pip.begin((900, 500), false);
        assert!(during != before && pip.session != during);
        // A settling that started in an earlier session sees the number change and stops.
        assert!(pip.session > during);
    }

    #[test]
    fn saves_size_without_a_position() {
        let g = geometry_to_save((1000, 600), false);
        assert_eq!(
            (g.x, g.y, g.width, g.height, g.maximized),
            (0, 0, 1000, 600, false)
        );
        assert_eq!(geometry_to_save((0, -5), true).width, 1);
    }

    #[test]
    fn the_audio_window_is_fixed_in_height_and_remembers_its_width() {
        assert_eq!(audio_window_size(440, 47), (440, 207));
        assert_eq!(audio_width(None, None), theme::AUDIO_CLIENT_W);
        // Never narrower than the minimum, never wider than the monitor.
        assert_eq!(audio_width(Some(100), None), theme::AUDIO_MIN_W);
        assert_eq!(audio_width(Some(900), Some(700)), 700);
        assert_eq!(audio_width(Some(500), Some(1920)), 500);
        assert_eq!(audio_width(Some(500), Some(200)), theme::AUDIO_MIN_W);
    }

    #[test]
    fn a_music_file_opens_the_compact_window_at_once() {
        let g = audio_initial(Some(520), Some((1920, 1080)));
        assert_eq!((g.width, g.height), (520, HEADER_MIN_H + 160));
        assert!(!g.maximized && g.restored);
        let default = audio_initial(None, None);
        assert_eq!(default.width, theme::AUDIO_CLIENT_W as i32);
    }

    #[test]
    fn the_audio_width_survives_a_restart_and_ignores_bad_files() {
        let dir = std::env::temp_dir().join(format!("lanterna-audio-width-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(load_audio_width(&dir), None);
        save_audio_width(&dir, 512).unwrap();
        assert_eq!(load_audio_width(&dir), Some(512));
        // Too narrow or not a number: ignored.
        std::fs::write(dir.join("audio-width"), "200").unwrap();
        assert_eq!(load_audio_width(&dir), None);
        std::fs::write(dir.join("audio-width"), "wide").unwrap();
        assert_eq!(load_audio_width(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
