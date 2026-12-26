//! The frames of an animated file, each drawn on the canvas as a browser shows it: RGBA of 8 bits
//! with straight alpha.

use std::fs::File;
use std::io::{self, BufReader, Read};

use crate::convert::{Failure, Refusal};
use crate::image::convert::MAX_SOURCE_BYTES;

use crate::image::save::{Ended, GIF_END, PNG_END, has_other_colours};

use super::{cut, unreadable, zeroed};

/// A frame of a GIF larger than the canvas and than this is not read: a few bytes can announce
/// four gigabytes.
const FRAME_PIXELS: usize = 1 << 20;

/// An ICC profile and code points, as the file has them.
type Described = (Option<Vec<u8>>, Option<[u8; 4]>);

pub(super) struct Source {
    /// Of the canvas.
    pub(super) size: (u32, u32),
    /// Frames drawn so far.
    pub(super) drawn: u32,
    pub(super) profile: Described,
    /// The file says of its colours what is not followed ([`has_other_colours`]).
    pub(super) other_colours: bool,
    /// The file lacks the mark of its end: what else is wrong with it comes of that.
    unended: bool,
    canvas: Vec<u8>,
    /// What is done to the canvas before the next frame.
    after: After,
    kind: Kind,
}

enum After {
    Nothing,
    /// The rectangle of the last frame becomes transparent.
    Clear([usize; 4]),
    /// The canvas goes back to what it was.
    Restore(Vec<u8>),
}

enum Kind {
    Gif {
        decoder: Box<::gif::Decoder<BufReader<Ended>>>,
        frame: Vec<u8>,
    },
    Png {
        reader: Box<png::Reader<BufReader<Ended>>>,
        frames: u32,
        frame: Vec<u8>,
    },
    Webp(Webp),
}

fn gif_failure(e: ::gif::DecodingError) -> Failure {
    match e {
        ::gif::DecodingError::UnexpectedEof => cut(),
        ::gif::DecodingError::Io(e) if e.kind() == io::ErrorKind::UnexpectedEof => cut(),
        e => unreadable(e.to_string()),
    }
}

fn png_failure(e: png::DecodingError) -> Failure {
    match e {
        png::DecodingError::IoError(e) if e.kind() == io::ErrorKind::UnexpectedEof => cut(),
        e => unreadable(e.to_string()),
    }
}

/// Puts the pixel `from`, of straight alpha, over `to`.
fn blend(to: &mut [u8], from: [u8; 4]) {
    let (over, under) = (u32::from(from[3]), u32::from(to[3]));
    if over == 255 || under == 0 {
        to.copy_from_slice(&from);
    } else if over > 0 {
        let under = under * (255 - over);
        let alpha = over * 255 + under;
        for c in 0..3 {
            let sum = u32::from(from[c]) * over * 255 + u32::from(to[c]) * under;
            to[c] = ((sum + alpha / 2) / alpha) as u8;
        }
        to[3] = ((alpha + 127) / 255) as u8;
    }
}

impl Source {
    fn new(size: (u32, u32), profile: Described, kind: Kind) -> Source {
        Source {
            size,
            drawn: 0,
            profile,
            other_colours: false,
            unended: false,
            canvas: Vec::new(),
            after: After::Nothing,
            kind,
        }
    }

    pub(super) fn gif(file: File) -> Result<Source, Failure> {
        let file = Ended::new(file, GIF_END)?;
        let unended = !file.is_whole();
        let mut options = ::gif::DecodeOptions::new();
        options.set_color_output(::gif::ColorOutput::Indexed);
        let decoder = options
            .read_info(BufReader::new(file))
            .map_err(gif_failure)?;
        let size = (decoder.width().into(), decoder.height().into());
        let kind = Kind::Gif {
            decoder: Box::new(decoder),
            frame: Vec::new(),
        };
        Ok(Source {
            unended,
            ..Source::new(size, (None, None), kind)
        })
    }

    pub(super) fn png(file: File) -> Result<Source, Failure> {
        let file = Ended::new(file, PNG_END)?;
        let unended = !file.is_whole();
        let mut decoder = png::Decoder::new(BufReader::new(file));
        decoder.set_transformations(
            png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
        );
        let reader = decoder.read_info().map_err(png_failure)?;
        let info = reader.info();
        let size = (info.width, info.height);
        let Some(frames) = info.animation_control().map(|a| a.num_frames) else {
            return Err(unreadable("the animation of the file cannot be followed"));
        };
        let icc = info.icc_profile.as_ref().map(|p| p.to_vec());
        let cicp = info.coding_independent_code_points.map(|c| {
            [
                c.color_primaries,
                c.transfer_function,
                c.matrix_coefficients,
                u8::from(c.is_video_full_range_image),
            ]
        });
        let other_colours = has_other_colours(info);
        let kind = Kind::Png {
            reader: Box::new(reader),
            frames,
            frame: Vec::new(),
        };
        Ok(Source {
            other_colours,
            unended,
            ..Source::new(size, (icc, cicp), kind)
        })
    }

    pub(super) fn webp(file: File) -> Result<Source, Failure> {
        let mut data = Vec::new();
        file.take(MAX_SOURCE_BYTES + 1)
            .read_to_end(&mut data)
            .map_err(|e| unreadable(e.to_string()))?;
        if data.len() as u64 > MAX_SOURCE_BYTES {
            return Err(unreadable("image file exceeds size limit"));
        }
        let (size, icc) = webp_head(&data)?;
        let kind = Kind::Webp(Webp {
            decoder: std::ptr::null_mut(),
            shown_at: 0,
            data,
        });
        Ok(Source::new(size, (icc, None), kind))
    }

    pub(super) fn canvas(&self) -> &[u8] {
        &self.canvas
    }

    /// Draws the next frame and returns how long it is shown, in microseconds; `None` when there
    /// is no more. The size of the canvas was looked at before.
    pub(super) fn draw(&mut self) -> Result<Option<u64>, Failure> {
        self.draw_next().map_err(|failure| match failure {
            Failure::Refused(Refusal::Unreadable(_)) if self.unended => cut(),
            failure => failure,
        })
    }

    fn draw_next(&mut self) -> Result<Option<u64>, Failure> {
        let (width, height) = (self.size.0 as usize, self.size.1 as usize);
        if self.canvas.is_empty() {
            self.canvas = zeroed(width * height * 4)?;
        }
        let canvas = &mut self.canvas;
        let micros = match &mut self.kind {
            Kind::Gif { decoder, frame } => {
                let Some(next) = decoder.next_frame_info().map_err(gif_failure)? else {
                    return Ok(None);
                };
                let (left, top) = (usize::from(next.left), usize::from(next.top));
                let (w, h) = (usize::from(next.width), usize::from(next.height));
                let (delay, dispose) = (next.delay, next.dispose);
                let transparent = next.transparent;
                let local = next.palette.clone();
                take_away(canvas, &mut self.after, width);
                if w * h > (width * height * 2).max(FRAME_PIXELS) {
                    return Err(unreadable("a frame is far larger than the animation"));
                }
                if frame.len() < w * h {
                    *frame = zeroed(w * h)?;
                }
                let pixels = &mut frame[..w * h];
                decoder.read_into_buffer(pixels).map_err(gif_failure)?;
                let Some(palette) = local.as_deref().or(decoder.global_palette()) else {
                    return Err(unreadable("a frame has no colours"));
                };
                // What is past the canvas is not seen. A frame all to the right of it has no
                // row to draw on.
                let mut seen = (
                    w.min(width.saturating_sub(left)),
                    h.min(height.saturating_sub(top)),
                );
                if seen.0 == 0 {
                    seen.1 = 0;
                }
                let area = [left.min(width), top.min(height), seen.0, seen.1];
                match dispose {
                    ::gif::DisposalMethod::Background => self.after = After::Clear(area),
                    ::gif::DisposalMethod::Previous => {
                        self.after = After::Restore(canvas.clone());
                    }
                    _ => {}
                }
                for y in 0..seen.1 {
                    let row = &pixels[y * w..][..seen.0];
                    let out = &mut canvas[((top + y) * width + left) * 4..][..seen.0 * 4];
                    for (index, out) in row.iter().zip(out.as_chunks_mut::<4>().0) {
                        if Some(*index) == transparent {
                            continue;
                        }
                        let at = usize::from(*index) * 3;
                        if let Some(colour) = palette.get(at..at + 3) {
                            *out = [colour[0], colour[1], colour[2], u8::MAX];
                        }
                    }
                }
                u64::from(delay) * 10_000
            }
            Kind::Png {
                reader,
                frames,
                frame,
            } => {
                if self.drawn >= *frames {
                    return Ok(None);
                }
                // The first frame may be the still picture, whose control has been read.
                if self.drawn > 0 || reader.info().frame_control.is_none() {
                    reader.next_frame_info().map_err(png_failure)?;
                }
                take_away(canvas, &mut self.after, width);
                let Some(control) = reader.info().frame_control else {
                    return Err(unreadable("the animation of the file cannot be followed"));
                };
                if frame.is_empty() {
                    let size = reader
                        .output_buffer_size()
                        .ok_or_else(|| unreadable("the picture is too large"))?;
                    *frame = zeroed(size)?;
                }
                let got = reader.next_frame(frame).map_err(png_failure)?;
                let (x, y) = (control.x_offset as usize, control.y_offset as usize);
                let (w, h) = (control.width as usize, control.height as usize);
                if x + w > width || y + h > height {
                    return Err(unreadable("a frame goes past the picture"));
                }
                let grey = got.color_type == png::ColorType::GrayscaleAlpha;
                match control.dispose_op {
                    png::DisposeOp::None => {}
                    png::DisposeOp::Background => self.after = After::Clear([x, y, w, h]),
                    // Before the first one there is nothing to go back to.
                    png::DisposeOp::Previous if self.drawn == 0 => {
                        self.after = After::Clear([x, y, w, h]);
                    }
                    png::DisposeOp::Previous => self.after = After::Restore(canvas.clone()),
                }
                let samples = if grey { 2 } else { 4 };
                for row in 0..h {
                    let from = &frame[row * got.line_size..][..w * samples];
                    let to = &mut canvas[((y + row) * width + x) * 4..][..w * 4];
                    for (from, to) in from.chunks_exact(samples).zip(to.as_chunks_mut::<4>().0) {
                        let pixel = match *from {
                            [v, a] => [v, v, v, a],
                            _ => [from[0], from[1], from[2], from[3]],
                        };
                        match control.blend_op {
                            png::BlendOp::Source => to.copy_from_slice(&pixel),
                            png::BlendOp::Over => blend(to, pixel),
                        }
                    }
                }
                let den = match control.delay_den {
                    0 => 100,
                    den => u64::from(den),
                };
                u64::from(control.delay_num) * 1_000_000 / den
            }
            Kind::Webp(webp) => {
                let Some(micros) = webp.next(canvas)? else {
                    return Ok(None);
                };
                micros
            }
        };
        self.drawn += 1;
        Ok(Some(micros))
    }
}

/// What the last frame leaves behind, done once there is a next one: after the last of all, the
/// canvas still shows it.
fn take_away(canvas: &mut Vec<u8>, after: &mut After, width: usize) {
    match std::mem::replace(after, After::Nothing) {
        After::Nothing => {}
        After::Clear([x, y, w, h]) => {
            for row in y..y + h {
                canvas[(row * width + x) * 4..][..w * 4].fill(0);
            }
        }
        After::Restore(before) => *canvas = before,
    }
}

/// An animated WebP and libwebp's decoder of it, made at the first frame.
struct Webp {
    decoder: *mut libwebp_sys::WebPAnimDecoder,
    /// Milliseconds at which the last frame ended.
    shown_at: i32,
    /// Read by the decoder as long as it lives.
    data: Vec<u8>,
}

/// The size of the canvas and the ICC profile.
type Head = ((u32, u32), Option<Vec<u8>>);

/// The size of the canvas and the ICC profile of the whole file `data`.
#[allow(unsafe_code)]
fn webp_head(data: &[u8]) -> Result<Head, Failure> {
    use libwebp_sys as w;
    let whole = w::WebPData {
        bytes: data.as_ptr(),
        size: data.len(),
    };
    // SAFETY: `data` outlives the demuxer, which is deleted before returning, and the iterator
    // is released before the demuxer goes.
    unsafe {
        let demuxer = w::WebPDemuxInternal(
            &whole,
            0,
            std::ptr::null_mut(),
            w::WEBP_DEMUX_ABI_VERSION as i32,
        );
        if demuxer.is_null() {
            // Also what a file that ends too soon gives.
            return Err(cut());
        }
        let size = (
            w::WebPDemuxGetI(demuxer, w::WebPFormatFeature::WEBP_FF_CANVAS_WIDTH),
            w::WebPDemuxGetI(demuxer, w::WebPFormatFeature::WEBP_FF_CANVAS_HEIGHT),
        );
        let mut found = std::mem::zeroed::<w::WebPChunkIterator>();
        let icc =
            (w::WebPDemuxGetChunk(demuxer, c"ICCP".as_ptr(), 1, &mut found) != 0).then(|| {
                let icc = std::slice::from_raw_parts(found.chunk.bytes, found.chunk.size).to_vec();
                w::WebPDemuxReleaseChunkIterator(&mut found);
                icc
            });
        w::WebPDemuxDelete(demuxer);
        Ok((size, icc))
    }
}

impl Webp {
    /// Draws the next frame into `canvas` and returns how long it is shown.
    #[allow(unsafe_code)]
    fn next(&mut self, canvas: &mut [u8]) -> Result<Option<u64>, Failure> {
        use libwebp_sys as w;
        let broken = || unreadable("the file cannot be decoded");
        // SAFETY: the decoder reads `data`, which is not touched and lives as long as it does.
        // The buffer it gives holds the whole canvas, of the size `canvas` was made with.
        unsafe {
            if self.decoder.is_null() {
                let mut options = std::mem::zeroed::<w::WebPAnimDecoderOptions>();
                if w::WebPAnimDecoderOptionsInit(&mut options) == 0 {
                    return Err(Failure::Tool("libwebp of another version".into()));
                }
                options.color_mode = w::WEBP_CSP_MODE::MODE_RGBA;
                options.use_threads = 0;
                let whole = w::WebPData {
                    bytes: self.data.as_ptr(),
                    size: self.data.len(),
                };
                self.decoder = w::WebPAnimDecoderNew(&whole, &options);
                if self.decoder.is_null() {
                    return Err(broken());
                }
            }
            if w::WebPAnimDecoderHasMoreFrames(self.decoder) == 0 {
                return Ok(None);
            }
            let mut pixels = std::ptr::null_mut::<u8>();
            let mut ends_at = 0;
            if w::WebPAnimDecoderGetNext(self.decoder, &mut pixels, &mut ends_at) == 0 {
                return Err(broken());
            }
            canvas.copy_from_slice(std::slice::from_raw_parts(pixels, canvas.len()));
            let lasts = u64::try_from(ends_at - self.shown_at).unwrap_or(0);
            self.shown_at = ends_at;
            Ok(Some(lasts * 1000))
        }
    }
}

impl Drop for Webp {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        if !self.decoder.is_null() {
            // SAFETY: made by `WebPAnimDecoderNew` and deleted once.
            unsafe { libwebp_sys::WebPAnimDecoderDelete(self.decoder.cast()) };
        }
    }
}
