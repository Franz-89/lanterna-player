//! A picture in memory: 8 or 16 bit samples, 3 (RGB) or 4 (RGBA) channels, rows without padding.

use crate::error::{CoreError, Result};
use crate::image::convert::check_dimensions;

/// Most bytes a picture held for editing may take: what is decoded, and what is rendered.
pub(crate) const MAX_PICTURE_BYTES: usize = 2 * 1024 * 1024 * 1024;

/// How many samples a picture of `width` x `height` with `channels` of `sample_bytes` bytes has,
/// or an error when it takes more than [`MAX_PICTURE_BYTES`].
pub(crate) fn picture_samples(
    width: u32,
    height: u32,
    channels: usize,
    sample_bytes: usize,
) -> Result<usize> {
    (width as usize)
        .checked_mul(height as usize)
        .and_then(|p| p.checked_mul(channels))
        .filter(|n| n.saturating_mul(sample_bytes) <= MAX_PICTURE_BYTES)
        .ok_or_else(|| CoreError::Io("the picture is too large to edit".into()))
}

/// The samples of a picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Samples {
    Eight(Vec<u8>),
    Sixteen(Vec<u16>),
}

impl Samples {
    fn len(&self) -> usize {
        match self {
            Samples::Eight(v) => v.len(),
            Samples::Sixteen(v) => v.len(),
        }
    }
}

/// One sample type: 8 or 16 bit.
pub(super) trait Sample: Copy + Default + Send + Sync {
    const SCALE: f32;
    fn get(self) -> f32;
    fn put(v: f32) -> Self;
}

impl Sample for u8 {
    const SCALE: f32 = 255.0;
    fn get(self) -> f32 {
        f32::from(self) / Self::SCALE
    }
    fn put(v: f32) -> Self {
        (v.clamp(0.0, 1.0) * Self::SCALE + 0.5) as u8
    }
}

impl Sample for u16 {
    const SCALE: f32 = 65_535.0;
    fn get(self) -> f32 {
        f32::from(self) / Self::SCALE
    }
    fn put(v: f32) -> Self {
        (v.clamp(0.0, 1.0) * Self::SCALE + 0.5) as u16
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PixelBuf {
    width: u32,
    height: u32,
    channels: usize,
    samples: Samples,
}

impl PixelBuf {
    /// A picture of `width` x `height` with 3 or 4 channels; the size is checked before anything
    /// is trusted and `samples` must hold exactly that many values.
    pub fn new(width: u32, height: u32, channels: usize, samples: Samples) -> Result<Self> {
        check_dimensions(width, height)?;
        if channels != 3 && channels != 4 {
            return Err(CoreError::InvalidArgument("channels must be 3 or 4".into()));
        }
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|p| p.checked_mul(channels));
        if expected != Some(samples.len()) {
            return Err(CoreError::InvalidArgument(
                "sample count does not match the size".into(),
            ));
        }
        Ok(Self {
            width,
            height,
            channels,
            samples,
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    pub fn samples(&self) -> &Samples {
        &self.samples
    }

    pub fn into_samples(self) -> Samples {
        self.samples
    }

    /// The red, green and blue of pixel number `index`, scaled to 8 bits.
    pub(super) fn rgb8(&self, index: usize) -> [u8; 3] {
        let at = index * self.channels;
        match &self.samples {
            Samples::Eight(v) => [v[at], v[at + 1], v[at + 2]],
            Samples::Sixteen(v) => [
                (v[at] >> 8) as u8,
                (v[at + 1] >> 8) as u8,
                (v[at + 2] >> 8) as u8,
            ],
        }
    }

    /// The red, green and blue of pixel number `index`, 0 to 1.
    pub(super) fn rgb(&self, index: usize) -> [f32; 3] {
        let at = index * self.channels;
        match &self.samples {
            Samples::Eight(v) => [v[at].get(), v[at + 1].get(), v[at + 2].get()],
            Samples::Sixteen(v) => [v[at].get(), v[at + 1].get(), v[at + 2].get()],
        }
    }
}
