//! Shared buffered PNG/APNG writer with fast compression.

use std::borrow::Cow;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use crate::error::{CoreError, Result};

/// Colour profile metadata to embed in the PNG header.
pub(in crate::image) enum ColorProfile<'a> {
    None,
    /// Coding-independent code points: `[primaries, transfer, matrix, full_range]`.
    Cicp([u8; 4]),
    /// Code points, and the light levels of the picture in nits (`cLLI`): the brightest pixel and
    /// the average of the brightest channel of each pixel. A player that knows the picture fits
    /// the screen does not tone map it.
    Hdr {
        cicp: [u8; 4],
        max_cll: f32,
        max_fall: f32,
    },
    /// Raw ICC profile bytes written as a compressed `iCCP` chunk.
    Icc(&'a [u8]),
}

/// Animation parameters for an APNG output.
pub(in crate::image) struct Animation {
    pub(in crate::image) frames: u32,
    pub(in crate::image) loops: u32,
}

/// Specification of a PNG or APNG file to write.
pub(in crate::image) struct PngSpec<'a> {
    pub(in crate::image) width: u32,
    pub(in crate::image) height: u32,
    pub(in crate::image) color: png::ColorType,
    pub(in crate::image) depth: png::BitDepth,
    pub(in crate::image) profile: ColorProfile<'a>,
    /// A TIFF payload written as the `eXIf` chunk (the orientation of the picture).
    pub(in crate::image) exif: Option<&'a [u8]>,
    pub(in crate::image) animation: Option<Animation>,
}

/// Chunks of the picture's own that travel with it: text and physical size.
#[derive(Default)]
pub(in crate::image) struct Ancillary {
    pub(in crate::image) latin1: Vec<png::text_metadata::TEXtChunk>,
    pub(in crate::image) compressed: Vec<png::text_metadata::ZTXtChunk>,
    pub(in crate::image) international: Vec<png::text_metadata::ITXtChunk>,
    pub(in crate::image) pixel_dims: Option<png::PixelDimensions>,
}

/// Streams one or more full-canvas frames to a PNG file.
pub(in crate::image) struct PngWriter {
    writer: png::Writer<BufWriter<File>>,
    /// Bytes of picture data in each chunk of a streamed frame.
    chunk: usize,
}

impl PngWriter {
    pub(in crate::image) fn create(out: &Path, spec: PngSpec<'_>) -> Result<Self> {
        Self::create_with(out, spec, Ancillary::default())
    }

    /// Like [`create`](Self::create), with `ancillary` chunks written before the picture data.
    pub(in crate::image) fn create_with(
        out: &Path,
        spec: PngSpec<'_>,
        ancillary: Ancillary,
    ) -> Result<Self> {
        Self::start(out, spec, ancillary, false)
    }

    /// Like [`create_with`](Self::create_with) for a file that is kept: it takes longer to write
    /// and is smaller.
    pub(in crate::image) fn create_packed(
        out: &Path,
        spec: PngSpec<'_>,
        ancillary: Ancillary,
    ) -> Result<Self> {
        Self::start(out, spec, ancillary, true)
    }

    fn start(out: &Path, spec: PngSpec<'_>, ancillary: Ancillary, packed: bool) -> Result<Self> {
        let file = File::create(out)?;
        let mut info = png::Info::with_size(spec.width, spec.height);
        info.color_type = spec.color;
        info.bit_depth = spec.depth;
        if let ColorProfile::Icc(icc) = spec.profile {
            info.icc_profile = Some(Cow::Borrowed(icc));
        }
        info.exif_metadata = spec.exif.map(Cow::Borrowed);
        info.uncompressed_latin1_text = ancillary.latin1;
        info.compressed_latin1_text = ancillary.compressed;
        info.utf8_text = ancillary.international;
        info.pixel_dims = ancillary.pixel_dims;

        let mut encoder = png::Encoder::with_info(BufWriter::new(file), info)
            .map_err(|e| CoreError::Io(e.to_string()))?;
        if packed {
            encoder.set_deflate_compression(png::DeflateCompression::Level(3));
            encoder.set_filter(png::Filter::Adaptive);
        } else {
            encoder.set_compression(png::Compression::Fast);
        }

        if let Some(anim) = spec.animation {
            encoder
                .set_animated(anim.frames, anim.loops)
                .map_err(|e| CoreError::Io(e.to_string()))?;
            encoder
                .set_blend_op(png::BlendOp::Source)
                .map_err(|e| CoreError::Io(e.to_string()))?;
            encoder
                .set_dispose_op(png::DisposeOp::None)
                .map_err(|e| CoreError::Io(e.to_string()))?;
        }

        let mut writer = encoder
            .write_header()
            .map_err(|e| CoreError::Io(e.to_string()))?;

        let (cicp, light) = match spec.profile {
            ColorProfile::Cicp(cicp) => (Some(cicp), None),
            ColorProfile::Hdr {
                cicp,
                max_cll,
                max_fall,
            } => (Some(cicp), Some((max_cll, max_fall))),
            _ => (None, None),
        };
        if let Some(cicp) = cicp {
            writer
                .write_chunk(png::chunk::cICP, &cicp)
                .map_err(|e| CoreError::Io(e.to_string()))?;
        }
        if let Some((max_cll, max_fall)) = light {
            writer
                .write_chunk(png::chunk::cLLI, &light_levels(max_cll, max_fall))
                .map_err(|e| CoreError::Io(e.to_string()))?;
        }

        // Large ones where the file is meant to be kept; else what the crate does.
        let chunk = if packed { 64 * 1024 } else { 4 * 1024 };
        Ok(Self { writer, chunk })
    }

    pub(in crate::image) fn write_frame(
        &mut self,
        pixels: &[u8],
        delay: Option<(u16, u16)>,
    ) -> Result<()> {
        if let Some((num, den)) = delay {
            self.writer
                .set_frame_delay(num, den)
                .map_err(|e| CoreError::Io(e.to_string()))?;
        }
        self.writer
            .write_image_data(pixels)
            .map_err(|e| CoreError::Io(e.to_string()))
    }

    /// Writes the image data of the one frame as the caller produces it: `fill` writes the rows
    /// (top first, as `write_frame` takes them) to the stream it is given, so the picture never has
    /// to be in memory whole.
    pub(in crate::image) fn write_streamed(
        &mut self,
        fill: impl FnOnce(&mut (dyn Write + Send)) -> Result<()>,
    ) -> Result<()> {
        let mut stream = self
            .writer
            .stream_writer_with_size(self.chunk)
            .map_err(|e| CoreError::Io(e.to_string()))?;
        fill(&mut stream)?;
        stream.finish().map_err(|e| CoreError::Io(e.to_string()))
    }

    pub(in crate::image) fn finish(self) -> Result<()> {
        self.writer
            .finish()
            .map_err(|e| CoreError::Io(e.to_string()))
    }
}

/// The payload of a `cLLI` chunk: both levels in units of 0.0001 nits.
fn light_levels(max_cll: f32, max_fall: f32) -> [u8; 8] {
    let units = |nits: f32| {
        (f64::from(nits.max(0.0)) * 10_000.0)
            .round()
            .min(f64::from(u32::MAX)) as u32
    };
    let mut out = [0u8; 8];
    out[..4].copy_from_slice(&units(max_cll).to_be_bytes());
    out[4..].copy_from_slice(&units(max_fall).to_be_bytes());
    out
}
