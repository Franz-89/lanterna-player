//! Screenshots: the picture as a PNG file.
//!
//! The sphere of a 360 video and the conversion of a log recording are drawn by the renderer, not by the
//! decoder. mpv draws both when it has a window of its own, so its own capture holds them. A host that
//! draws through the render API ([`RenderHost`]) projects the sphere itself, and mpv's capture there is
//! made from the decoded frame alone, not even turned upright: for those pictures the host draws the
//! still ([`RenderHost::save_still`], [`Player::render_still`]).

use std::sync::mpsc::TryRecvError;

use super::*;

/// A picture the host has to draw for a screenshot ([`RenderHost::save_still`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Still {
    /// The 360 view as it is on screen, at the size of the host's surface.
    View,
    /// The whole frame at the size it is shown at without scaling (aspect and rotation applied).
    Frame { width: u32, height: u32 },
}

/// Who draws the picture of a screenshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Capture {
    /// mpv's `screenshot-to-file` with this mode.
    Mpv(&'static str),
    Host(Still),
}

/// Subtitles stay out of every screenshot; mpv's `video` capture leaves them out by itself.
const NO_SUBTITLES: [(&str, &str); 2] =
    [("sub-visibility", "no"), ("secondary-sub-visibility", "no")];

/// Colours of an ordinary screen: a host may have mpv draw for an HDR one.
const SCREEN_COLOURS: [(&str, &str); 4] = [
    ("target-trc", "auto"),
    ("target-prim", "auto"),
    ("target-peak", "auto"),
    ("dither-depth", "auto"),
];

/// The options of the place of a picture file: they belong to the file, which has no crop.
const PICTURE_PLACE: [(&str, &str); 3] = [
    ("file-local-options/video-zoom", "0"),
    ("file-local-options/video-pan-x", "0"),
    ("file-local-options/video-pan-y", "0"),
];

/// How hard mpv tries to make the PNG small, 0 to 9. Its own choice (7) takes about eight times longer for a
/// file a tenth to a third smaller.
pub(super) const PNG_COMPRESSION: &str = "1";

/// How long a change of the log colours may take to reach the picture: at the end of a file mpv decodes the
/// frame again, which takes some tenths of a second.
const LOG_COLORS_PATIENCE: Duration = Duration::from_secs(2);

/// The tags the retagging filter of the log colours sets (`log_colors::FILTER`), as mpv reports them.
const LOG_COLORS_TAGS: [(&str, &str); 2] = [("gamma", "bt.1886"), ("primaries", "bt.709")];

/// Whether every sample of mpv's pixel format `name` fits in 8 bits. A format this does not know does not:
/// then nothing is cut.
fn is_eight_bits(name: &str) -> bool {
    // Planes of one byte have no number at the end (`yuv420p`, `gbrap`), deeper ones do (`yuv420p10`).
    name.ends_with('p')
        || matches!(
            name,
            "nv12" | "nv21" | "nv16" | "nv24" | "gray" | "yap8" | "pal8" | "uyvy422" | "yuyv422"
        )
        || matches!(
            name,
            "rgb24"
                | "bgr24"
                | "rgba"
                | "bgra"
                | "argb"
                | "abgr"
                | "rgb0"
                | "bgr0"
                | "0rgb"
                | "0bgr"
        )
}

/// Whether a still gives this mpv option another value for a moment ([`Player::render_still`]): whoever sets
/// one holds [`Shared::still_options`].
pub(super) fn is_still_option(name: &str) -> bool {
    [&NO_SUBTITLES[..], &SCREEN_COLOURS, &view360::FORCED_OPTIONS]
        .iter()
        .any(|list| list.iter().any(|(option, _)| *option == name))
}

/// How often each of [`NO_SUBTITLES`] was set by someone else than a screenshot.
pub(super) type SubtitleWrites = [u64; NO_SUBTITLES.len()];

/// Subtitles hidden for a capture that does not keep the lock.
struct Hidden<'a> {
    held: Held<'a>,
    writes: SubtitleWrites,
}

/// mpv options with other values for as long as this lives. Dropping it puts the previous values back,
/// also when what it was made for fails.
struct Held<'a> {
    mpv: &'a Mpv,
    before: Vec<(&'static str, Value)>,
}

/// What an option had. As text mpv rounds a zoom or a pan to six decimals: the picture on screen could come
/// back a pixel further on.
enum Value {
    Number(f64),
    Text(String),
}

impl Value {
    fn read(mpv: &Mpv, name: &str) -> Result<Value> {
        if name.contains("video-zoom") || name.contains("video-pan-") {
            mpv.get_property_f64(name).map(Value::Number)
        } else {
            mpv.get_property_string(name).map(Value::Text)
        }
    }

    fn is(&self, text: &str) -> bool {
        match self {
            Value::Number(number) => text.parse() == Ok(*number),
            Value::Text(before) => before == text,
        }
    }

    fn write(&self, mpv: &Mpv, name: &str) -> Result<()> {
        match self {
            Value::Number(number) => mpv.set_property_f64(name, *number),
            Value::Text(text) => mpv.set_property_string(name, text),
        }
    }
}

impl<'a> Held<'a> {
    fn new(mpv: &'a Mpv, options: &[(&'static str, &'static str)]) -> Held<'a> {
        let mut held = Held {
            mpv,
            before: Vec::new(),
        };
        for &(name, value) in options {
            // An option this libmpv does not have has nothing to hide.
            let Ok(before) = Value::read(mpv, name) else {
                continue;
            };
            if before.is(value) {
                continue;
            }
            match mpv.set_property_string(name, value) {
                Ok(()) => held.before.push((name, before)),
                Err(e) => log::warn!("cannot set {name}={value} for the screenshot: {e}"),
            }
        }
        held
    }
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        for (name, value) in self.before.drain(..).rev() {
            if let Err(e) = value.write(self.mpv, name) {
                log::warn!("cannot set {name} back after the screenshot: {e}");
            }
        }
    }
}

/// The size of a frame shown without scaling, from mpv's `video-out-params`: `dw` x `dh` have the aspect
/// applied but not the rotation.
fn upright_size(dw: i64, dh: i64, rotate: i64) -> Option<(u32, u32)> {
    let (w, h) = (u32::try_from(dw).ok()?, u32::try_from(dh).ok()?);
    if w == 0 || h == 0 {
        return None;
    }
    Some(if rotate.rem_euclid(180) == 90 {
        (h, w)
    } else {
        (w, h)
    })
}

impl Shared {
    /// The lock over the options of [`is_still_option`], to set `name`.
    pub(super) fn lock_to_set(&self, name: &str) -> MutexGuard<'_, SubtitleWrites> {
        let mut writes = lock(&self.still_options);
        if let Some(i) = NO_SUBTITLES.iter().position(|(option, _)| *option == name) {
            writes[i] += 1;
        }
        writes
    }

    fn hide_subtitles(&self) -> Hidden<'_> {
        let writes = lock(&self.still_options);
        Hidden {
            held: Held::new(&self.mpv, &NO_SUBTITLES),
            writes: *writes,
        }
    }

    /// Puts back what [`Shared::hide_subtitles`] changed, except what was set since: that is wanted now.
    fn show_subtitles(&self, mut hidden: Hidden) {
        let writes = lock(&self.still_options);
        hidden.held.before.retain(|(name, _)| {
            NO_SUBTITLES
                .iter()
                .position(|(option, _)| option == name)
                .is_none_or(|i| writes[i] == hidden.writes[i])
        });
        // Within the lock.
        drop(hidden);
    }

    /// Waits until mpv shows the picture with the log colours that are set. The hook works at once, the
    /// filter that retags the picture only with the next frame it passes; between the two the colours are
    /// neither the old nor the new ones. Never on the GL thread, nor with the file lock held.
    pub(super) fn wait_for_log_colors(&self) {
        // A picture has no log colours, and one in tiles is always tagged by a filter: what the decoder
        // says and what is shown never agree.
        if self.is_in_tiles() {
            return;
        }
        let began = Instant::now();
        let read = |name: String| self.mpv.get_property_string(&name).ok();
        while began.elapsed() < LOG_COLORS_PATIENCE && !self.stop.load(Ordering::SeqCst) {
            let filter = lock(&self.log).has_filter();
            // Both: a wide-gamut recording may already have the curve the filter gives, and differ only in
            // its primaries.
            let mut in_place = true;
            for (tag, retagged) in LOG_COLORS_TAGS {
                let Some(shown) = read(format!("video-out-params/{tag}")) else {
                    return;
                };
                let wanted = if filter {
                    Some(retagged.to_owned())
                } else {
                    read(format!("video-params/{tag}"))
                };
                in_place &= wanted.is_none_or(|wanted| wanted == shown);
            }
            if in_place {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// The size of the picture on screen shown without scaling; an error before there is one.
    fn upright_frame(&self, rotate: i64) -> Result<(u32, u32)> {
        let read = |name: &str| self.mpv.get_property_i64(name).unwrap_or(0);
        upright_size(
            read("video-out-params/dw"),
            read("video-out-params/dh"),
            rotate,
        )
        .ok_or_else(|| CoreError::InvalidArgument("there is no picture to save".into()))
    }

    fn capture(&self) -> Result<Capture> {
        let rotate = self
            .mpv
            .get_property_i64("video-out-params/rotate")
            .unwrap_or(0);
        if lock(&self.v360).active {
            // `video` would render the view at the size of the merged source (8192x1344 for a GoPro
            // MAX: 10 s or more to encode, and a strip cut out of the sphere). The picture on screen is
            // what the user wants.
            if !self.render_api {
                return Ok(Capture::Mpv("window"));
            }
            self.upright_frame(rotate)?;
            return Ok(Capture::Host(Still::View));
        }
        let from_decoder = rotate == 0 && lock(&self.log).choice.is_off();
        // A file that cannot be saved as a picture (audio) is captured by mpv, which gives its cover.
        let audio = lock(&self.file).profile().is_some_and(|p| !p.screenshot);
        if !self.render_api || audio || from_decoder {
            return Ok(Capture::Mpv("video"));
        }
        let (width, height) = self.upright_frame(rotate)?;
        Ok(Capture::Host(Still::Frame { width, height }))
    }

    /// `gpu-next` draws a capture with 16 bits and alpha unless told otherwise, whatever the source is: for
    /// 8 bits that is three times the data and nothing more to see.
    fn set_png_depth(&self) {
        let format = self
            .mpv
            .get_property_string("video-params/hw-pixelformat")
            .or_else(|_| self.mpv.get_property_string("video-params/pixelformat"));
        // mpv's capture under the render API has the depth of the source by itself, and its transparency.
        let deep = self.render_api || !format.is_ok_and(|name| is_eight_bits(&name));
        if let Err(e) = self
            .mpv
            .set_property_bool("screenshot-high-bit-depth", deep)
        {
            log::warn!("cannot choose the depth of the screenshot: {e}");
        }
    }

    fn save_picture(&self, path: &str) -> Result<()> {
        if let Some((original, adjustments)) = self.edited_still() {
            // Drawn at full size as a save would, whoever draws the screen: mpv's captures scale the
            // edited picture and place the vignette for the part on screen.
            return Ok(crate::image::save::write_png(
                &original,
                &adjustments,
                &self.cache_dir.join("images"),
                Some(self.mpv.lib()),
                Path::new(path),
            )?);
        }
        let generation = lock(&self.file).generation;
        // A photo shown in HDR is captured as the SDR picture it is.
        let _original = self.show_original_for_capture();
        self.wait_for_log_colors();
        match self.capture()? {
            Capture::Mpv(mode) => {
                // The command returns when the PNG is written, which takes seconds for a large picture:
                // nobody waits for it, so the lock is not kept.
                let hidden = (mode == "window").then(|| self.hide_subtitles());
                self.set_png_depth();
                let result = self.mpv.command(&["screenshot-to-file", path, mode]);
                if let Some(hidden) = hidden {
                    self.show_subtitles(hidden);
                }
                result
            }
            Capture::Host(still) => {
                // The lock is not kept: the host's GL thread takes it to draw.
                let host = lock(&self.render_host)
                    .clone()
                    .ok_or_else(|| CoreError::InvalidArgument("no renderer attached".into()))?;
                if !host.save_still(still, path.to_owned()) {
                    return Err(CoreError::Io("the picture could not be drawn".into()));
                }
                if lock(&self.file).generation != generation {
                    return Err(CoreError::Io("another file was opened meanwhile".into()));
                }
                Ok(())
            }
        }
    }
}

impl Player {
    /// Saves the current picture (without subtitles) to `path`: the view on screen while a 360 video is
    /// shown as a sphere, else the whole frame at its own size, with the log colours if they are on.
    /// While the photo editor is open it is the edited picture as shown, at full size.
    /// Either a complete picture is in the file when this returns `Ok`, or an error comes back and no
    /// file is left (never an empty one). Not on the GL thread of a `render_api` host: it waits for it.
    pub fn screenshot(&self, path: &Path) -> Result<()> {
        let p = path_str(path)?;
        let Some(s) = self.playing()? else {
            return Err(CoreError::Unsupported("a screenshot of a 3D model".into()));
        };
        let result = s.save_picture(p);
        let written = std::fs::metadata(path).map_or(0, |m| m.len());
        if result.is_ok() && written > 0 {
            return Ok(());
        }
        let _ = std::fs::remove_file(path);
        log::warn!("screenshot not saved: {result:?}, {written} bytes written");
        result.and(Err(CoreError::Io(
            "the screenshot file was not written".into(),
        )))
    }

    /// Draws `still` for a screenshot into framebuffer `fbo` (`width` x `height` pixels, first row at the
    /// top): the current frame in the colours of an ordinary screen, without subtitles; a
    /// [`Still::Frame`] also without the zoom, pan and crop of the window. For a [`Still::View`] this is
    /// the flat picture the host then projects. Call it like [`Player::render_frame`], from
    /// [`RenderHost::save_still`]'s work on the GL thread. The options it changes are back when it
    /// returns; the host then draws its surface again.
    ///
    /// mpv answers a change of these options only after its video thread, and that one may be waiting for
    /// this thread to take a frame. Another thread therefore changes them, while this one takes the frames.
    pub fn render_still(&self, still: Still, fbo: i32, width: i32, height: i32) -> Result<()> {
        let Some(s) = self.playing()? else {
            return Err(CoreError::Unsupported("a screenshot of a 3D model".into()));
        };
        let picture = lock(&s.image_view).is_image;
        std::thread::scope(|scope| {
            let (changed, ready) = channel::<()>();
            let (finish, drawn) = channel::<()>();
            let options = scope.spawn(move || {
                let _options = lock(&s.still_options);
                let _held =
                    [&NO_SUBTITLES[..], &SCREEN_COLOURS].map(|options| Held::new(&s.mpv, options));
                let _place = match still {
                    Still::View => None,
                    Still::Frame { .. } if picture => Some(Held::new(&s.mpv, &PICTURE_PLACE)),
                    Still::Frame { .. } => Some(Held::new(&s.mpv, &view360::FORCED_OPTIONS)),
                };
                s.still_drawn.store(true, Ordering::SeqCst);
                let _ = changed.send(());
                // Until the picture is drawn, or the drawing side is gone.
                let _ = drawn.recv();
            });
            while matches!(ready.try_recv(), Err(TryRecvError::Empty)) {
                s.take_frame();
            }
            let result = self.draw_still(still, fbo, width, height);
            drop(finish);
            while !options.is_finished() {
                s.take_frame();
            }
            result
        })
    }

    fn draw_still(&self, still: Still, fbo: i32, width: i32, height: i32) -> Result<()> {
        let draw = |width, height| -> Result<()> {
            if self.draw_frame(fbo, width, height, false)? {
                self.report_swap();
            }
            Ok(())
        };
        if matches!(still, Still::Frame { .. }) {
            // mpv reads the options of the picture's place again when the size of the target changes.
            let small = if (width, height) == (16, 16) { 8 } else { 16 };
            draw(width.min(small), height.min(small))?;
        }
        draw(width, height)
    }
}

impl Shared {
    /// A file starts (hook `on_preloaded`). mpv may have changed files in the middle of a still (a
    /// slideshow), and the still then put the place of the old picture back onto the new file. Its lock is
    /// free only when it is done, so this comes last.
    pub(super) fn clear_place_after_still(&self, is_image: bool) {
        let _options = lock(&self.still_options);
        if !self.still_drawn.swap(false, Ordering::SeqCst) {
            return;
        }
        // The crop chosen for videos does not reach a picture.
        let crop = is_image.then_some(("file-local-options/panscan", "0"));
        for (name, value) in PICTURE_PLACE.into_iter().chain(crop) {
            if let Err(e) = self.mpv.set_property_string(name, value) {
                log::warn!("cannot set {name}={value} for the new file: {e}");
            }
        }
    }

    /// Takes the frame mpv may be waiting to have drawn, else rests for a moment. GL thread.
    fn take_frame(&self) {
        if let Some(ctx) = lock(&self.render).as_ref()
            && ctx.update()
        {
            match ctx.take_frame() {
                Ok(()) => return ctx.report_swap(),
                Err(e) => log::warn!("cannot take a video frame: {e}"),
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[cfg(test)]
mod tests {
    use super::{is_eight_bits, upright_size};

    #[test]
    fn only_known_formats_of_one_byte_are_eight_bits() {
        for name in [
            "yuv420p", "yuvj420p", "gbrp", "yuva444p", "nv12", "rgb24", "bgra", "gray",
        ] {
            assert!(is_eight_bits(name), "{name}");
        }
        for name in [
            "yuv420p10",
            "yuv422p12le",
            "gbrp16",
            "p010",
            "p210",
            "rgb48",
            "rgba64",
            "gray16",
            "gbrpf32",
            "rgb30",
            "x2bgr10",
            "d3d11",
            "",
        ] {
            assert!(!is_eight_bits(name), "{name}");
        }
    }

    #[test]
    fn a_turned_frame_swaps_its_sides() {
        assert_eq!(upright_size(1920, 1080, 0), Some((1920, 1080)));
        assert_eq!(upright_size(1920, 1080, 180), Some((1920, 1080)));
        assert_eq!(upright_size(1920, 1080, 90), Some((1080, 1920)));
        assert_eq!(upright_size(1920, 1080, 270), Some((1080, 1920)));
        assert_eq!(upright_size(0, 1080, 0), None);
        assert_eq!(upright_size(-1, 1080, 0), None);
    }
}
