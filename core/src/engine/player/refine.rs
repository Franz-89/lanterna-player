//! Pictures made while the one on screen is shown: a sharper rendering of a drawing zoomed past
//! its pixels, the development of a camera file shown through its preview, and the conversion of
//! the next picture of a slideshow.
//!
//! Each job runs on a thread of its own that holds the player only weakly and is never joined:
//! the player stopping or another file loading makes its result useless, and it is dropped when
//! the job ends.

use super::hdr::Ahead;
use super::load::sniff_image;
use super::*;
use crate::image::prepare::{Prepared, prepare, prepare_developed, prepare_hdr, prepare_sharper};
use crate::image::sharper::next_long_side;
use crate::image::{ImageFormat, find_gain_map};

/// The view must stay as it is this long before a sharper rendering is looked at.
const SETTLE: Duration = Duration::from_millis(200);

/// The sharper renderings of the drawing on screen.
#[derive(Debug, Default)]
pub(super) struct Sharper {
    /// When the view is looked at (it changed, and has not changed since).
    pub(super) settle_at: Option<Instant>,
    /// A worker draws or develops (one at a time, whatever file it works for).
    pub(super) drawing: bool,
    /// The file generation the three fields below are about.
    generation: u64,
    /// The longest side asked for since that file loaded: never asked again, nor asked smaller.
    asked_long: u32,
    /// A rendering failed: no other is tried for this file.
    pub(super) failed: bool,
    /// The video track of mpv that holds the rendering added last.
    pub(super) track: Option<i64>,
    /// The video track the picture had before the first rendering was added.
    pub(super) original: Option<i64>,
}

impl Sharper {
    pub(super) fn of(&mut self, generation: u64) -> &mut Self {
        if self.generation != generation {
            *self = Self {
                settle_at: self.settle_at,
                drawing: self.drawing,
                generation,
                ..Self::default()
            };
        }
        self
    }
}

/// The conversion of the next picture of the slideshow into the cache.
#[derive(Debug, Default)]
pub(super) struct Prefetch {
    /// The picture shown (file generation) and the entry converted for it, last tried.
    last: Option<(u64, PathBuf)>,
    running: bool,
    /// The generation of the picture whose step waits for the worker.
    waiting: Option<u64>,
}

impl Prefetch {
    /// Whether a worker should convert `next`, the entry after the picture of `generation`: one
    /// worker at a time, and one try for each picture shown.
    pub(super) fn wanted(&self, generation: u64, next: &Path) -> bool {
        !self.running
            && self
                .last
                .as_ref()
                .is_none_or(|(g, entry)| *g != generation || entry != next)
    }

    pub(super) fn start(&mut self, generation: u64, next: PathBuf) {
        self.last = Some((generation, next));
        self.running = true;
    }

    /// The step after the picture of `generation` is due for `next`: true (and the step is
    /// remembered) when a worker still converts that entry.
    pub(super) fn wait_for(&mut self, generation: u64, next: &Path) -> bool {
        let converting = self.running && self.last.as_ref().is_some_and(|(_, entry)| entry == next);
        if converting {
            self.waiting = Some(generation);
        }
        converting
    }

    /// The worker ended (a failed conversion too). Returns the generation of the picture whose
    /// step was waiting for it.
    pub(super) fn finish(&mut self) -> Option<u64> {
        self.running = false;
        self.waiting.take()
    }
}

impl Shared {
    /// The view of the picture changed: it is looked at again once it has been still for [`SETTLE`].
    pub(super) fn view_unsettled(&self) {
        lock(&self.sharper).settle_at = Some(Instant::now() + SETTLE);
        self.wake_events();
    }

    /// Event thread: looks at the view when it has settled, and draws a sharper rendering of a
    /// drawing shown with more than one screen pixel to each of its pixels.
    pub(super) fn check_sharper(self: &Arc<Self>) {
        {
            let mut sharper = lock(&self.sharper);
            match sharper.settle_at {
                Some(at) if Instant::now() >= at => sharper.settle_at = None,
                _ => return,
            }
        }
        if self.editing() {
            return;
        }
        let (generation, source, sniffed) = {
            let f = lock(&self.file);
            let (Some(sniffed), Some(source)) = (f.image, f.converted_from.as_deref()) else {
                return;
            };
            if !f.loaded || sniffed.format != ImageFormat::Svg {
                return;
            }
            (f.generation, PathBuf::from(source), sniffed)
        };
        let (covered, (width, height)) = {
            let iv = lock(&self.image_view);
            let basis = iv.drawing_basis();
            match basis {
                Some(basis) if iv.usable() && iv.generation == generation => basis,
                _ => return,
            }
        };
        let long = {
            let mut sharper = lock(&self.sharper);
            let sharper = sharper.of(generation);
            if sharper.drawing || sharper.failed {
                return;
            }
            // The rendering asked for last may not be on screen yet: it counts as shown.
            let shown_long = width.max(height).max(1);
            let scale = f64::from(shown_long.max(sharper.asked_long)) / f64::from(shown_long);
            let pixels = |side: u32| (f64::from(side) * scale).round() as u32;
            let Some(long) = next_long_side(pixels(width), pixels(height), covered) else {
                return;
            };
            sharper.drawing = true;
            sharper.asked_long = long;
            long
        };
        let what = format!("draw the picture again with {long} pixels");
        self.spawn_rendering(
            generation,
            what,
            |_| true,
            move |cache| prepare_sharper(&source, sniffed, cache, long),
        );
    }

    /// Event thread: a camera file that is shown through a small preview is developed by a worker
    /// as soon as it is on screen (and no other worker is busy), and the development replaces the
    /// preview.
    pub(super) fn check_development(self: &Arc<Self>) {
        let (generation, source, sniffed) = {
            let mut f = lock(&self.file);
            if !f.develop_pending || !f.loaded || !f.is_image() {
                return;
            }
            let (Some(sniffed), Some(source)) = (f.image, f.converted_from.as_deref()) else {
                return;
            };
            let source = PathBuf::from(source);
            {
                let mut sharper = lock(&self.sharper);
                let sharper = sharper.of(f.generation);
                if sharper.drawing || sharper.failed {
                    return;
                }
                sharper.drawing = true;
            }
            f.develop_pending = false;
            (f.generation, source, sniffed)
        };
        self.spawn_rendering(
            generation,
            "develop the picture".into(),
            |_| true,
            move |cache| prepare_developed(&source, sniffed, cache),
        );
    }

    /// Makes a rendering of the picture on screen on a thread of its own, and puts it in place of
    /// that picture when it is done and `wanted` still says so. `what` says what the worker does,
    /// for the log. The caller has set `drawing`.
    pub(super) fn spawn_rendering(
        self: &Arc<Self>,
        generation: u64,
        what: String,
        wanted: impl FnOnce(&Shared) -> bool + Send + 'static,
        make: impl FnOnce(&Path) -> Result<Prepared> + Send + 'static,
    ) {
        let cache = self.cache_dir.join("images");
        let player = Arc::downgrade(self);
        let worker_what = what.clone();
        let spawned = std::thread::Builder::new()
            .name("lanterna-image-rendering".into())
            .spawn(move || {
                let made = make(&cache);
                if let Some(s) = player.upgrade() {
                    s.rendering_done(generation, &worker_what, made, wanted);
                }
            });
        if let Err(e) = spawned {
            log::warn!("cannot {what}: {e}");
            let mut sharper = lock(&self.sharper);
            sharper.drawing = false;
            sharper.failed = true;
        }
    }

    /// A worker ended: the rendering replaces the picture on screen unless another file loaded
    /// meanwhile. The view is looked at again, as it may have moved further in.
    fn rendering_done(
        &self,
        generation: u64,
        what: &str,
        made: Result<Prepared>,
        wanted: impl FnOnce(&Shared) -> bool,
    ) {
        let result = made.and_then(|made| {
            // Asked with the lock held, so what `wanted` looks at does not change before the swap.
            let mut f = lock(&self.file);
            if wanted(self) {
                self.swap_in(&mut f, generation, &made.file)
            } else {
                Ok(())
            }
        });
        {
            let mut sharper = lock(&self.sharper);
            sharper.drawing = false;
            sharper.settle_at = Some(Instant::now());
            match result {
                // Given up: nothing went wrong.
                Err(CoreError::Cancelled) => {}
                Err(e) if sharper.generation == generation && !sharper.failed => {
                    sharper.failed = true;
                    log::warn!("cannot {what}: {e}");
                }
                _ => {}
            }
        }
        self.wake_events();
    }

    /// Lets mpv probe the next file it opens by itself: a still is opened with the demuxer named
    /// (`image::load_options`), and file-local options reach what `video-add` opens as well, which
    /// is not that kind of file. The demuxer of the picture is open already and stays.
    pub(super) fn free_demuxer_choice(&self) {
        if let Err(e) = self
            .mpv
            .set_property_string("file-local-options/demuxer-lavf-format", "")
        {
            log::debug!("cannot free the demuxer choice: {e}");
        }
    }

    /// Shows `file`, a better rendering of the picture on screen, in place of it: mpv gets it as a
    /// video track and selects it, so the picture stays on screen, nothing is loaded again and no
    /// event of a new file arrives. The rendering added before is removed, so mpv holds at most two.
    /// Does nothing when another file loaded meanwhile, or the picture is shown as a 360 view. A clip
    /// on screen keeps the screen: the rendering waits for the picture to come back. The caller holds
    /// `file`.
    pub(super) fn swap_in(&self, f: &mut FileCtx, generation: u64, file: &Path) -> Result<()> {
        if self.stop.load(Ordering::SeqCst)
            || f.generation != generation
            || !f.loaded
            || !f.is_image()
        {
            return Ok(());
        }
        if f.motion_play.is_some() {
            f.rendering_waiting = Some(file.to_path_buf());
            return Ok(());
        }
        let _apply = lock(&self.v360_apply);
        {
            let iv = lock(&self.image_view);
            if !iv.usable() || iv.generation != generation {
                return Ok(());
            }
        }
        self.free_demuxer_choice();
        let before = self
            .mpv
            .get_property_string("vid")
            .ok()
            .and_then(|vid| vid.parse::<i64>().ok());
        self.mpv
            .command(&["video-add", path_str(file)?, "select"])
            .map_err(|e| CoreError::Io(e.to_string()))?;
        let added = self
            .mpv
            .get_property_string("vid")
            .ok()
            .and_then(|vid| vid.parse::<i64>().ok());
        let older = {
            let mut sharper = lock(&self.sharper);
            let sharper = sharper.of(generation);
            if sharper.track.is_none() {
                sharper.original = before;
            }
            std::mem::replace(&mut sharper.track, added)
        };
        self.sync_swapped_turn(f);
        self.hdr_swapped_in(generation);
        if let Some(older) = older
            && let Err(e) = self.mpv.command(&["video-remove", &older.to_string()])
        {
            log::warn!("cannot remove the older rendering {older}: {e}");
        }
        Ok(())
    }

    /// Event thread: while a slideshow shows a picture, a worker converts the next entry of the
    /// playlist into the cache (when it needs it), so its step does not do it.
    pub(super) fn check_prefetch(self: &Arc<Self>) {
        if !lock(&self.slideshow).is_running() {
            return;
        }
        let (generation, next) = {
            let f = lock(&self.file);
            if !(f.loaded && f.slideshow_shown && f.is_image()) {
                return;
            }
            let Some(next) = f.playlist.as_ref().and_then(FolderPlaylist::peek_next) else {
                return;
            };
            (f.generation, next.to_path_buf())
        };
        {
            let mut prefetch = lock(&self.prefetch);
            if !prefetch.wanted(generation, &next) {
                return;
            }
            prefetch.start(generation, next.clone());
        }
        let cache = self.cache_dir.join("images");
        let hdr = super::hdr::ahead_of(self);
        let player = Arc::downgrade(self);
        let spawned = std::thread::Builder::new()
            .name("lanterna-image-prefetch".into())
            .spawn(move || {
                let done = catch_unwind(AssertUnwindSafe(|| convert_ahead(&next, &cache, hdr)));
                match done {
                    Ok(Err(e)) => log::warn!("cannot convert {} ahead: {e}", next.display()),
                    Err(_) => log::error!("panic converting {} ahead", next.display()),
                    Ok(Ok(())) => {}
                }
                if let Some(s) = player.upgrade() {
                    s.prefetch_done();
                }
            });
        if let Err(e) = spawned {
            log::warn!("cannot convert the next picture ahead: {e}");
            lock(&self.prefetch).finish();
        }
    }

    /// The worker ended: a step that waited for it goes on.
    fn prefetch_done(&self) {
        let waiting = lock(&self.prefetch).finish();
        if let Some(generation) = waiting
            && lock(&self.file).generation == generation
        {
            lock(&self.slideshow).release();
            self.wake_events();
        }
    }
}

/// Converts `path` into the cache when it opens as a picture mpv cannot read, and makes the HDR
/// rendering of a photo with a gain map when there is a screen for it.
fn convert_ahead(path: &Path, cache: &Path, hdr: Option<Ahead>) -> Result<()> {
    let Some(sniffed) = sniff_image(path) else {
        return Ok(());
    };
    if sniffed.format.needs_conversion() {
        prepare(path, sniffed, cache)?;
    } else if let Some(hdr) = hdr
        && let Some(gain_map) = find_gain_map(path, &crate::image::meta::read(path))
    {
        prepare_hdr(&gain_map, sniffed, cache, hdr.screen, &hdr.lib, &hdr.cancel)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_worker_at_a_time_and_one_try_for_each_picture_shown() {
        let (a, b) = (Path::new("a.svg"), Path::new("b.svg"));
        let mut p = Prefetch::default();
        assert!(p.wanted(1, a));
        p.start(1, a.to_path_buf());
        assert!(!p.wanted(1, a), "already running");
        assert!(!p.wanted(2, b), "one worker at a time");
        assert_eq!(p.finish(), None);
        assert!(!p.wanted(1, a), "tried for this picture");
        assert!(p.wanted(1, b), "another entry (the playlist moved)");
        assert!(p.wanted(2, a), "the next picture shown");
    }

    #[test]
    fn a_step_waits_only_for_the_entry_being_converted() {
        let (a, b) = (Path::new("a.svg"), Path::new("b.svg"));
        let mut p = Prefetch::default();
        assert!(!p.wait_for(1, a), "nothing runs");
        p.start(1, a.to_path_buf());
        assert!(!p.wait_for(1, b), "another entry: the step does its own");
        assert!(p.wait_for(1, a));
        assert_eq!(p.finish(), Some(1));
        assert!(!p.wait_for(1, a), "done: the step finds the cache");
        assert_eq!(p.finish(), None);
    }

    #[test]
    fn a_failed_conversion_ends_the_wait_like_a_good_one() {
        let a = Path::new("a.svg");
        let mut p = Prefetch::default();
        p.start(3, a.to_path_buf());
        assert!(p.wait_for(3, a));
        assert_eq!(p.finish(), Some(3));
        assert!(!p.wanted(3, a), "no second try for the same picture");
    }

    #[test]
    fn the_sharper_state_starts_again_for_each_file_but_keeps_its_worker() {
        let mut s = Sharper::default();
        let state = s.of(1);
        state.drawing = true;
        state.asked_long = 8192;
        state.failed = true;
        state.track = Some(2);
        assert_eq!(s.of(1).asked_long, 8192);
        let state = s.of(2);
        assert!(state.drawing, "the worker of the file before still runs");
        assert_eq!(
            (state.asked_long, state.failed, state.track),
            (0, false, None)
        );
    }
}
