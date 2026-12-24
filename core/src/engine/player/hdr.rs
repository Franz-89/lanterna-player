//! The HDR rendering of a photo with a gain map.
//!
//! The photo is shown as it is first. When the host says its screen shows HDR
//! ([`Player::set_hdr_screen`]) and the picture is on screen, a worker applies the gain map and the
//! rendering takes the place of the picture, the way the development of a camera file does
//! (`refine.rs`). When the screen goes away or changes, the picture goes back to its own track and,
//! for a new screen, the rendering is made again.

use super::*;
use crate::engine::mpv::MpvLib;
use crate::image::HdrScreen;
use crate::image::prepare::prepare_hdr;

/// The screen the host reported, and the rendering made for it.
#[derive(Debug, Default)]
pub(super) struct HdrCtl {
    /// The screen of the host (rounded), `None` when it does not show HDR.
    screen: Option<HdrScreen>,
    /// The rendering on screen or on its way there: the file generation and the screen it is for.
    target: Option<(u64, HdrScreen)>,
    /// A change the listener has not heard of yet, with the generation of the file it is about.
    notice: Option<(u64, bool)>,
    /// A screenshot shows the picture's own track for a moment: the rendering is left as it is.
    held: bool,
    /// Gives up the rendering being made.
    cancel: Arc<AtomicBool>,
    /// Gives up the renderings made ahead of a slideshow: set when the player ends.
    closing: Arc<AtomicBool>,
}

/// What the rendering of the next picture of a slideshow is made with.
pub(super) struct Ahead {
    pub(super) screen: HdrScreen,
    pub(super) lib: Arc<MpvLib>,
    pub(super) cancel: Arc<AtomicBool>,
}

/// How long a capture waits for the picture's own track to be on screen.
const CAPTURE_PATIENCE: Duration = Duration::from_secs(2);

/// The picture's own track on screen in place of the HDR rendering, so that a screenshot is what it
/// is for any photo (SDR); the rendering comes back when this is dropped.
pub(super) struct OriginalShown<'a> {
    shared: &'a Shared,
    generation: u64,
    rendering: i64,
}

impl Drop for OriginalShown<'_> {
    fn drop(&mut self) {
        let f = lock(&self.shared.file);
        let _apply = lock(&self.shared.v360_apply);
        let same_file = f.generation == self.generation && f.loaded;
        if same_file && !self.shared.stop.load(Ordering::SeqCst) {
            if let Err(e) = self.shared.mpv.set_property_i64("vid", self.rendering) {
                log::warn!("cannot show the HDR rendering again after the screenshot: {e}");
            }
            self.shared.sync_swapped_turn(&f);
        }
        let mut hdr = lock(&self.shared.hdr);
        hdr.held = false;
        if same_file {
            hdr.notice = Some((self.generation, true));
        }
        drop(hdr);
        self.shared.wake_events();
    }
}

impl Shared {
    /// A rendering was put in place of the picture of file `generation`: the host is told when it
    /// is the HDR one.
    pub(super) fn hdr_swapped_in(&self, generation: u64) {
        let mut hdr = lock(&self.hdr);
        if hdr.target.is_some_and(|(g, _)| g == generation) {
            hdr.notice = Some((generation, true));
        }
        drop(hdr);
        self.wake_events();
    }

    /// Puts the picture's own track on screen while a screenshot is taken, when the HDR rendering is
    /// what is shown; `None` when it is not (nothing to do). Not on the event thread: it waits for
    /// the picture to change.
    pub(super) fn show_original_for_capture(&self) -> Option<OriginalShown<'_>> {
        let shown = {
            let f = lock(&self.file);
            if !f.loaded || !f.is_image() || f.motion_play.is_some() {
                return None;
            }
            let generation = f.generation;
            if !lock(&self.hdr).target.is_some_and(|(g, _)| g == generation) {
                return None;
            }
            let _apply = lock(&self.v360_apply);
            let (rendering, original) = {
                let mut sharper = lock(&self.sharper);
                let sharper = sharper.of(generation);
                (sharper.track?, sharper.original?)
            };
            let on_screen = self.mpv.get_property_string("vid").ok()?;
            if on_screen != rendering.to_string() {
                return None;
            }
            self.mpv.set_property_i64("vid", original).ok()?;
            self.sync_swapped_turn(&f);
            let mut hdr = lock(&self.hdr);
            hdr.held = true;
            hdr.notice = Some((generation, false));
            OriginalShown {
                shared: self,
                generation,
                rendering,
            }
        };
        self.wake_events();
        let began = Instant::now();
        // The colours are unavailable while mpv sets the new track up, then not PQ any more.
        while began.elapsed() < CAPTURE_PATIENCE && !self.stop.load(Ordering::SeqCst) {
            match self.mpv.get_property_string("video-params/gamma") {
                Ok(gamma) if gamma != "pq" => break,
                _ => std::thread::sleep(Duration::from_millis(10)),
            }
        }
        self.wait_for_log_colors();
        self.wait_for_turn_filter(began);
        Some(shown)
    }

    /// The filter of a picture in tiles works from the next frame it passes: waits for that frame.
    fn wait_for_turn_filter(&self, began: Instant) {
        let Some((turn, primaries)) = self.turn_filter_says() else {
            return;
        };
        let read = |name| self.mpv.get_property_string(name).ok();
        while began.elapsed() < CAPTURE_PATIENCE && !self.stop.load(Ordering::SeqCst) {
            let turned = read("video-out-params/rotate") == Some(turn.to_string());
            if turned && (primaries.is_none() || read("video-out-params/primaries") == primaries) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Gives up the rendering being made: another file takes the place of its photo.
    pub(super) fn cancel_hdr_rendering(&self) {
        lock(&self.hdr).cancel.store(true, Ordering::Relaxed);
    }

    /// The player ends: every rendering being made is given up.
    pub(super) fn close_hdr(&self) {
        let hdr = lock(&self.hdr);
        hdr.cancel.store(true, Ordering::Relaxed);
        hdr.closing.store(true, Ordering::Relaxed);
    }

    /// Event thread: the host is told of the HDR rendering that took the place of the picture or
    /// left it, if the file is still the one it is about.
    pub(super) fn check_hdr_notice(&self) {
        let Some((generation, shown)) = lock(&self.hdr).notice.take() else {
            return;
        };
        if lock(&self.file).generation == generation {
            self.call_listener("on_hdr_picture_changed", |l| {
                l.on_hdr_picture_changed(shown);
            });
        }
    }

    /// Event thread: puts the HDR rendering on the picture on screen, takes it away, or makes a
    /// new one, as the screen says. Cheap when there is no screen and no rendering.
    pub(super) fn check_hdr(self: &Arc<Self>) {
        let (screen, target) = {
            let hdr = lock(&self.hdr);
            if hdr.held {
                return;
            }
            (hdr.screen, hdr.target)
        };
        if screen.is_none() && target.is_none() {
            return;
        }
        // The photo editor shows the picture as it is; the rendering is made again after it.
        if self.editing() {
            return;
        }
        let mut f = lock(&self.file);
        if !f.loaded || !f.is_image() {
            return;
        }
        let generation = f.generation;
        let target = target.filter(|(g, _)| *g == generation).map(|(_, s)| s);
        let Some(gain_map) = f.gain_map.clone() else {
            lock(&self.hdr).target = None;
            return;
        };
        // The clip has the screen, and a 360 view is no picture: the next turn finds them gone.
        if f.motion_play.is_some() {
            return;
        }
        {
            let iv = lock(&self.image_view);
            if !iv.usable() || iv.generation != generation {
                return;
            }
        }
        match (screen, target) {
            (Some(screen), Some(shown)) if screen == shown => {}
            (Some(screen), _) => {
                let Some(sniffed) = f.image else { return };
                drop(f);
                self.render_hdr(generation, gain_map, sniffed, screen);
            }
            (None, Some(_)) => {
                let put_back = self
                    .swap_out_hdr(&mut f, generation)
                    .inspect_err(|e| {
                        log::warn!("cannot put the picture back after the HDR rendering: {e}");
                    })
                    .unwrap_or(false);
                let mut hdr = lock(&self.hdr);
                hdr.target = None;
                if put_back {
                    hdr.notice = Some((generation, false));
                }
            }
            (None, None) => {}
        }
    }

    /// Makes the rendering for `screen` on a worker of its own and puts it in place of the picture,
    /// unless the screen changed meanwhile.
    fn render_hdr(
        self: &Arc<Self>,
        generation: u64,
        gain_map: crate::image::GainMapSource,
        sniffed: crate::image::Sniffed,
        screen: HdrScreen,
    ) {
        {
            let mut sharper = lock(&self.sharper);
            let sharper = sharper.of(generation);
            if sharper.drawing || sharper.failed {
                return;
            }
            sharper.drawing = true;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut hdr = lock(&self.hdr);
            hdr.target = Some((generation, screen));
            hdr.cancel = Arc::clone(&cancel);
        }
        let lib = Arc::clone(self.mpv.lib());
        self.spawn_rendering(
            generation,
            "render the picture in HDR".into(),
            move |s| lock(&s.hdr).screen == Some(screen) && !s.editing(),
            move |cache| prepare_hdr(&gain_map, sniffed, cache, screen, &lib, &cancel),
        );
    }

    /// The photo editor opens: the picture's own track is on screen again, and no rendering counts as
    /// made.
    pub(super) fn drop_hdr_rendering(&self, f: &mut FileCtx) {
        let generation = f.generation;
        if lock(&self.hdr).target.is_none_or(|(g, _)| g != generation) {
            return;
        }
        let put_back = self
            .swap_out_hdr(f, generation)
            .inspect_err(|e| log::warn!("cannot put the picture back to edit it: {e}"))
            .unwrap_or(false);
        let mut hdr = lock(&self.hdr);
        hdr.target = None;
        if put_back {
            hdr.notice = Some((generation, false));
        }
    }

    /// Puts the picture's own track back and drops the rendering; whether there was one. Lock
    /// order as in `swap_in`.
    fn swap_out_hdr(&self, f: &mut FileCtx, generation: u64) -> Result<bool> {
        if self.stop.load(Ordering::SeqCst) || f.generation != generation || f.motion_play.is_some()
        {
            return Ok(false);
        }
        let _apply = lock(&self.v360_apply);
        {
            let iv = lock(&self.image_view);
            if !iv.usable() || iv.generation != generation {
                return Ok(false);
            }
        }
        let (track, original) = {
            let mut sharper = lock(&self.sharper);
            let sharper = sharper.of(generation);
            (sharper.track.take(), sharper.original)
        };
        let Some(track) = track else {
            return Ok(false);
        };
        if let Some(original) = original {
            self.mpv
                .set_property_i64("vid", original)
                .map_err(|e| CoreError::Io(e.to_string()))?;
        }
        self.sync_swapped_turn(f);
        self.mpv
            .command(&["video-remove", &track.to_string()])
            .map_err(|e| CoreError::Io(e.to_string()))?;
        Ok(true)
    }
}

impl Player {
    /// Tells the player whether the screen the picture is shown on shows HDR, and how: `None` for
    /// a screen that does not (or one with less than 10% above its SDR white). The numbers are
    /// rounded (10 nits for the white, 100 for the peak) so that a slider that moves a little does
    /// not make the picture again. A photo with a gain map (`ImageDetails::hdr`) is then shown in
    /// HDR once its own picture is on screen; with `None` it goes back to its own picture.
    /// Starts as `None`. The host asks its system when a photo with a gain map loads, when the
    /// display changes and when the window moves to another one.
    pub fn set_hdr_screen(&self, screen: Option<HdrScreen>) -> Result<()> {
        let s = self.alive()?;
        let screen = screen.and_then(|s| HdrScreen::new(s.white_nits, s.peak_nits));
        let changed = std::mem::replace(&mut lock(&s.hdr).screen, screen) != screen;
        if changed {
            s.wake_events();
        }
        Ok(())
    }

    /// The screen as the player holds it now (rounded).
    pub fn hdr_screen(&self) -> Option<HdrScreen> {
        lock(&self.alive().ok()?.hdr).screen
    }
}

/// What the next picture of a slideshow is rendered with, when the screen shows HDR.
pub(super) fn ahead_of(shared: &Shared) -> Option<Ahead> {
    let hdr = lock(&shared.hdr);
    Some(Ahead {
        screen: hdr.screen?,
        lib: Arc::clone(shared.mpv.lib()),
        cancel: Arc::clone(&hdr.closing),
    })
}
