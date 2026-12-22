//! Applies the gain map: the HDR picture as a 16 bit BT.2020 PQ PNG, made row by row so that the
//! picture is never in memory as floats.

use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::path::Path;

use rayon::prelude::*;

use super::params::{GainForm, GainMapParams};
use super::{GainMapSource, HdrScreen};
use crate::error::{CoreError, Result};
use crate::image::convert::png_out::{ColorProfile, PngSpec, PngWriter};
use crate::image::convert::{MAX_SOURCE_BYTES, check_dimensions};
use crate::image::orientation::exif_tiff;
use crate::image::pq::{CICP_BT2020_PQ, pq_signal};

/// Entries in the table that turns a map value into a gain (it is smooth, so it is interpolated).
const GAIN_STEPS: usize = 1024;
/// Entries in the table of the PQ curve, over the square root of the light.
const PQ_STEPS: usize = 4096;
/// Bytes of the rows that are made and written together.
const BAND_BYTES: usize = 4 * 1024 * 1024;
/// Pixels looked at to find the brightest one and the average of the picture.
const LEVEL_SAMPLES: u64 = 1_500_000;
/// Largest gain map file.
const MAX_MAP_BYTES: u64 = 64 * 1024 * 1024;
/// Bytes of a pixel of the output: three 16 bit channels.
const OUT_PIXEL: usize = 6;

fn io_error(e: impl std::fmt::Display) -> CoreError {
    CoreError::Io(format!("HDR rendering: {e}"))
}

/// A decoded JPEG: 8 bit, one channel (a gray gain map) or three.
struct Decoded {
    width: usize,
    height: usize,
    channels: usize,
    data: Vec<u8>,
}

fn decode(bytes: &[u8]) -> Result<Decoded> {
    let reader = || image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Jpeg);
    let (w, h) = reader().into_dimensions().map_err(io_error)?;
    check_dimensions(w, h)?;
    let decoded = reader().decode().map_err(io_error)?;
    let (width, height) = (decoded.width() as usize, decoded.height() as usize);
    Ok(match decoded {
        image::DynamicImage::ImageLuma8(gray) => Decoded {
            width,
            height,
            channels: 1,
            data: gray.into_raw(),
        },
        other => Decoded {
            width,
            height,
            channels: 3,
            data: other.into_rgb8().into_raw(),
        },
    })
}

/// `len` bytes of the file at `at`.
fn read_range(file: &mut File, at: u64, len: u64, limit: u64) -> Result<Vec<u8>> {
    if len == 0 || len > limit {
        return Err(io_error("a picture of the file is too large"));
    }
    file.seek(SeekFrom::Start(at))?;
    let mut bytes = vec![0u8; usize::try_from(len).map_err(io_error)?];
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// The sRGB transfer curve, signal to linear light.
fn srgb_to_linear(v: f32) -> f32 {
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// The Rec.709 transfer curve, signal to linear light.
fn rec709_to_linear(v: f32) -> f32 {
    if v < 0.081 {
        v / 4.5
    } else {
        ((v + 0.099) / 1.099).powf(1.0 / 0.45)
    }
}

/// The gain a map value `t` (0 to 1) stands for, on a screen with `headroom`, for channel `c`.
fn gain(p: &GainMapParams, c: usize, weight: f32, headroom: f32, t: f32) -> f32 {
    match p.form {
        GainForm::Exponent => {
            let recovery = t.powf(1.0 / p.gamma[c]);
            let log_boost = p.min[c] + (p.max[c] - p.min[c]) * recovery;
            (log_boost * weight).exp2()
        }
        GainForm::Apple => {
            let image_headroom = p.capacity_max.exp2();
            let effective = headroom.min(image_headroom).max(1.0);
            1.0 + (effective - 1.0) * rec709_to_linear(t)
        }
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// The gain map's rows around the row of the picture: the two it lies between and the weight of the
/// second.
struct MapRows {
    first: usize,
    second: usize,
    fraction: f32,
}

/// Everything the pixels need, made once.
struct Plan<'a> {
    base: &'a Decoded,
    map: &'a Decoded,
    /// For each column of the picture, the two columns of the map it lies between and the weight
    /// of the second.
    columns: Vec<(usize, usize, f32)>,
    eotf: [f32; 256],
    gains: [Vec<f32>; 3],
    offset_sdr: [f32; 3],
    offset_hdr: [f32; 3],
    matrix: [[f32; 3]; 3],
    white: f32,
    peak: f32,
    pq: Vec<f32>,
}

/// Where a picture coordinate falls between map pixels: the pair and the weight of the second.
fn between(at: usize, picture: usize, map: usize) -> (usize, usize, f32) {
    let centre =
        ((at as f32 + 0.5) * map as f32 / picture as f32 - 0.5).clamp(0.0, (map - 1) as f32);
    let first = centre.floor() as usize;
    (first, (first + 1).min(map - 1), centre - first as f32)
}

impl<'a> Plan<'a> {
    fn new(
        base: &'a Decoded,
        map: &'a Decoded,
        source: &GainMapSource,
        screen: HdrScreen,
    ) -> Plan<'a> {
        let p = &source.params;
        let headroom = screen.headroom() as f32;
        let weight = p.weight(headroom);
        let gains = std::array::from_fn(|c| {
            (0..=GAIN_STEPS)
                .map(|i| gain(p, c, weight, headroom, i as f32 / GAIN_STEPS as f32))
                .collect()
        });
        let (white, peak) = (screen.white_nits as f32, screen.peak_nits as f32);
        let pq = (0..=PQ_STEPS)
            .map(|i| {
                let s = i as f64 / PQ_STEPS as f64;
                (pq_signal(f64::from(peak) * s * s) * 65_535.0) as f32
            })
            .collect();
        Plan {
            base,
            map,
            columns: (0..base.width)
                .map(|x| between(x, base.width, map.width))
                .collect(),
            eotf: std::array::from_fn(|v| srgb_to_linear(v as f32 / 255.0)),
            gains,
            offset_sdr: p.offset_sdr,
            offset_hdr: p.offset_hdr,
            matrix: source.to_bt2020,
            white,
            peak,
            pq,
        }
    }

    fn map_rows(&self, y: usize) -> MapRows {
        let (first, second, fraction) = between(y, self.base.height, self.map.height);
        MapRows {
            first,
            second,
            fraction,
        }
    }

    /// The map at the pixel `x` of the row, bilinearly, as a gain for each channel.
    fn gains_at(&self, rows: &MapRows, x: usize) -> [f32; 3] {
        let (left, right, across) = self.columns[x];
        let m = self.map;
        let sample = |channel: usize| {
            let at =
                |y: usize, x: usize| f32::from(m.data[(y * m.width + x) * m.channels + channel]);
            let top = lerp(at(rows.first, left), at(rows.first, right), across);
            let bottom = lerp(at(rows.second, left), at(rows.second, right), across);
            lerp(top, bottom, rows.fraction) / 255.0
        };
        let table = |c: usize, t: f32| {
            let p = t.clamp(0.0, 1.0) * GAIN_STEPS as f32;
            let i = (p as usize).min(GAIN_STEPS - 1);
            lerp(self.gains[c][i], self.gains[c][i + 1], p - i as f32)
        };
        if m.channels == 1 {
            let g = table(0, sample(0));
            [g; 3]
        } else {
            std::array::from_fn(|c| table(c, sample(c)))
        }
    }

    /// The pixel `x` of the row `y`: linear BT.2020 light in nits, not above the screen's peak.
    fn nits(&self, rows: &MapRows, y: usize, x: usize) -> [f32; 3] {
        let at = (y * self.base.width + x) * 3;
        let sdr = &self.base.data[at..at + 3];
        let boost = self.gains_at(rows, x);
        let hdr: [f32; 3] = std::array::from_fn(|c| {
            let lit = (self.eotf[usize::from(sdr[c])] + self.offset_sdr[c]) * boost[c];
            (lit - self.offset_hdr[c]).max(0.0)
        });
        self.matrix.map(|row| {
            let light = row[0] * hdr[0] + row[1] * hdr[1] + row[2] * hdr[2];
            (light * self.white).clamp(0.0, self.peak)
        })
    }

    fn code(&self, nits: f32) -> u16 {
        let p = (nits / self.peak).clamp(0.0, 1.0).sqrt() * PQ_STEPS as f32;
        let i = (p as usize).min(PQ_STEPS - 1);
        lerp(self.pq[i], self.pq[i + 1], p - i as f32).round() as u16
    }

    fn fill_row(&self, y: usize, out: &mut [u8]) {
        let rows = self.map_rows(y);
        for (x, pixel) in out.as_chunks_mut::<OUT_PIXEL>().0.iter_mut().enumerate() {
            for (c, nits) in self.nits(&rows, y, x).into_iter().enumerate() {
                pixel[c * 2..c * 2 + 2].copy_from_slice(&self.code(nits).to_be_bytes());
            }
        }
    }

    /// The rows `first..first + count` as PNG data.
    fn band(&self, first: usize, count: usize) -> Vec<u8> {
        let row_bytes = self.base.width * OUT_PIXEL;
        let mut band = vec![0u8; count * row_bytes];
        band.par_chunks_mut(row_bytes)
            .enumerate()
            .for_each(|(i, row)| self.fill_row(first + i, row));
        band
    }

    /// Writes the picture's rows: the next band is made while the one before is written.
    fn write_rows(&self, out: &mut (dyn Write + Send)) -> Result<()> {
        let height = self.base.height;
        let band_rows = (BAND_BYTES / (self.base.width * OUT_PIXEL)).clamp(8, 256);
        let mut pending: Option<Vec<u8>> = None;
        let mut y = 0;
        while y < height || pending.is_some() {
            let rows = band_rows.min(height - y);
            let (written, made) = rayon::join(
                || {
                    pending
                        .as_deref()
                        .map_or(Ok(()), |band| out.write_all(band))
                },
                || (rows > 0).then(|| self.band(y, rows)),
            );
            written?;
            pending = made;
            y += rows;
        }
        Ok(())
    }

    /// The brightest pixel and the average of the brightest channel of each pixel, in nits, from a
    /// grid of about [`LEVEL_SAMPLES`] pixels.
    fn light_levels(&self) -> (f32, f32) {
        let (w, h) = (self.base.width, self.base.height);
        let step = (((w * h) as f64 / LEVEL_SAMPLES as f64).sqrt().ceil() as usize).max(1);
        let (max, sum, count) = (0..h)
            .step_by(step)
            .collect::<Vec<_>>()
            .into_par_iter()
            .map(|y| {
                let rows = self.map_rows(y);
                (0..w)
                    .step_by(step)
                    .fold((0f32, 0f64, 0u64), |(m, s, n), x| {
                        let top = self.nits(&rows, y, x).into_iter().fold(0.0, f32::max);
                        (m.max(top), s + f64::from(top), n + 1)
                    })
            })
            .reduce(
                || (0.0, 0.0, 0),
                |a, b| (a.0.max(b.0), a.1 + b.1, a.2 + b.2),
            );
        (max, (sum / count.max(1) as f64) as f32)
    }
}

/// Writes into `out` the HDR rendering of the photo whose gain map is `source`, for `screen`: a 16
/// bit BT.2020 PQ PNG whose white is `screen.white_nits`, with the light levels it really has. The
/// base picture is not turned upright, so the PNG carries `orientation` (EXIF, `1..=8`) as the
/// photo does and the rendering comes out turned like it.
pub(crate) fn render(
    source: &GainMapSource,
    screen: HdrScreen,
    orientation: u8,
    out: &Path,
) -> Result<()> {
    let mut file = File::open(&source.path)?;
    let base = decode(&read_range(&mut file, 0, source.offset, MAX_SOURCE_BYTES)?)?;
    let map = decode(&read_range(
        &mut file,
        source.offset,
        source.len,
        MAX_MAP_BYTES,
    )?)?;
    let plan = Plan::new(&base, &map, source, screen);
    let (max_cll, max_fall) = plan.light_levels();
    let exif = exif_tiff(orientation);
    let mut writer = PngWriter::create(
        out,
        PngSpec {
            width: u32::try_from(base.width).map_err(io_error)?,
            height: u32::try_from(base.height).map_err(io_error)?,
            color: png::ColorType::Rgb,
            depth: png::BitDepth::Sixteen,
            profile: ColorProfile::Hdr {
                cicp: CICP_BT2020_PQ,
                max_cll,
                max_fall,
            },
            exif: (orientation != 1).then_some(&exif[..]),
            animation: None,
        },
    )?;
    writer.write_streamed(|stream| plan.write_rows(stream))?;
    writer.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::pq::pq_code;

    #[test]
    fn the_pq_table_stays_within_a_few_codes_of_the_curve() {
        let flat = |channels| Decoded {
            width: 2,
            height: 2,
            channels,
            data: vec![0; 4 * channels],
        };
        let (base, map) = (flat(3), flat(1));
        let source = GainMapSource {
            path: Default::default(),
            offset: 0,
            len: 0,
            params: GainMapParams {
                min: [0.0; 3],
                max: [2.0; 3],
                gamma: [1.0; 3],
                offset_sdr: [0.0; 3],
                offset_hdr: [0.0; 3],
                capacity_min: 0.0,
                capacity_max: 2.0,
                base_is_hdr: false,
                use_base_colour_space: true,
                form: GainForm::Exponent,
            },
            to_bt2020: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        };
        for peak in [200.0, 1000.0, 4000.0] {
            let plan = Plan::new(&base, &map, &source, HdrScreen::new(100.0, peak).unwrap());
            let mut worst = 0u32;
            for i in 0..=3000 {
                let nits = peak as f32 * (i as f32 / 3000.0).powi(3);
                worst = worst.max(u32::from(pq_code(nits)).abs_diff(u32::from(plan.code(nits))));
            }
            assert!(worst <= 40, "peak {peak}: {worst} codes of 65535");
        }
    }
}
