//! Shared buffered PNG/APNG writer with fast compression.

use std::borrow::Cow;
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

use crate::error::{CoreError, Result};

/// Colour profile metadata to embed in the PNG header.
pub(super) enum ColorProfile<'a> {
    None,
    /// Coding-independent code points: `[primaries, transfer, matrix, full_range]`.
    Cicp([u8; 4]),
    /// Raw ICC profile bytes written as a compressed `iCCP` chunk.
    Icc(&'a [u8]),
}

/// Animation parameters for an APNG output.
pub(super) struct Animation {
    pub(super) frames: u32,
    pub(super) loops: u32,
}

/// Specification of a PNG or APNG file to write.
pub(super) struct PngSpec<'a> {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) color: png::ColorType,
    pub(super) depth: png::BitDepth,
    pub(super) profile: ColorProfile<'a>,
    /// A TIFF payload written as the `eXIf` chunk (the orientation of the picture).
    pub(super) exif: Option<&'a [u8]>,
    pub(super) animation: Option<Animation>,
}

/// Streams one or more full-canvas frames to a PNG file.
pub(super) struct PngWriter {
    writer: png::Writer<BufWriter<File>>,
}

impl PngWriter {
    pub(super) fn create(out: &Path, spec: PngSpec<'_>) -> Result<Self> {
        let file = File::create(out)?;
        let mut info = png::Info::with_size(spec.width, spec.height);
        info.color_type = spec.color;
        info.bit_depth = spec.depth;
        if let ColorProfile::Icc(icc) = spec.profile {
            info.icc_profile = Some(Cow::Borrowed(icc));
        }
        info.exif_metadata = spec.exif.map(Cow::Borrowed);

        let mut encoder = png::Encoder::with_info(BufWriter::new(file), info)
            .map_err(|e| CoreError::Io(e.to_string()))?;
        encoder.set_compression(png::Compression::Fast);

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

        if let ColorProfile::Cicp(cicp) = spec.profile {
            writer
                .write_chunk(png::chunk::cICP, &cicp)
                .map_err(|e| CoreError::Io(e.to_string()))?;
        }

        Ok(Self { writer })
    }

    pub(super) fn write_frame(&mut self, pixels: &[u8], delay: Option<(u16, u16)>) -> Result<()> {
        if let Some((num, den)) = delay {
            self.writer
                .set_frame_delay(num, den)
                .map_err(|e| CoreError::Io(e.to_string()))?;
        }
        self.writer
            .write_image_data(pixels)
            .map_err(|e| CoreError::Io(e.to_string()))
    }

    pub(super) fn finish(self) -> Result<()> {
        self.writer
            .finish()
            .map_err(|e| CoreError::Io(e.to_string()))
    }
}
