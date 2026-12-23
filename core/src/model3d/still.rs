//! A still picture of a model made on the CPU, with no GPU and no mpv: what the recent files, the
//! OS media controls and the phone remote show for a 3D file.
//!
//! [`render_still`] draws the default view (`OrbitCamera` home pose, the `ModelFrame` light, the
//! background of the viewer) with a z-buffer rasteriser: 2 x 2 supersampling, bands of sample rows
//! drawn in parallel, triangles in batches so the memory stays bounded whatever the scene holds.
//! The picture is the same on every thread count: a sample is decided by the triangles in index
//! order, and bands never share a sample.
//!
//! One file per concern: `raster` (clipping, snapping, edge walking), `shade` (the fragment shader of
//! `core/shaders/model.wgsl` in Rust), `texels` (the textures a still needs, reduced).
//!
//! The look follows the shader: hemisphere light, key and fill, two-sided shading, base colour, vertex
//! colour, base colour texture, alpha mask, blended parts last. It does not draw metal reflections
//! beyond the shader's own sky term, emissive textures, mipmaps or the wireframe. The numbers of the
//! lighting come from the shader text: `shade.rs` lists each of them with the line it copies and a
//! test fails when `model.wgsl` changes one.

mod points;
mod raster;
mod shade;
#[cfg(test)]
mod tests;
mod texels;

use rayon::prelude::*;

use super::color::linear_to_srgb_u8;
use super::math::{DepthRange, multiply};
use super::plan::{DrawPlan, Run};
use super::{BACKGROUND, ModelFrame, ModelLayers, OrbitCamera, Scene, light_for_view};
use raster::{BAND_ROWS, Band, Context, Seq};
use shade::Shader;

/// Samples per pixel side.
const SUPERSAMPLE: usize = 2;
/// The longest side of a picture; a bigger request is cut to it.
pub const MAX_SIDE: u32 = 2048;
/// Triangles prepared and drawn together: bounds the memory of the working lists.
const BATCH: u64 = 1 << 17;
/// Touches (rows and samples) a band may spend per sample it holds, so a scene of a million
/// full-screen triangles ends in a bounded time. Typical views use a few tens.
const OVERDRAW_BUDGET: i64 = 512;

/// A picture: `rgb` holds `width * height` pixels of 3 bytes, rows top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StillImage {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

impl StillImage {
    /// The picture as a JPEG file at `quality` (1..=100).
    pub fn encode_jpeg(&self, quality: u8) -> std::io::Result<Vec<u8>> {
        let mut out = Vec::new();
        ::image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality.clamp(1, 100))
            .encode(
                &self.rgb,
                self.width,
                self.height,
                ::image::ExtendedColorType::Rgb8,
            )
            .map_err(std::io::Error::other)?;
        Ok(out)
    }
}

/// The frame of the default view of `scene` in a picture of `aspect` (width over height): the home
/// pose of the orbit camera, framed as the viewer frames it, and the light of the viewer.
pub fn home_frame(scene: &Scene, aspect: f64) -> ModelFrame {
    let aspect = if aspect.is_finite() && aspect > 0.0 {
        aspect
    } else {
        1.0
    };
    // As `ModelView::frame`: the fit looks at the narrower side only.
    let camera = OrbitCamera::new(&scene.bounds, scene.up, aspect.min(1.0));
    let view = camera.view_matrix();
    ModelFrame {
        view,
        projection: camera.projection_matrix(aspect, DepthRange::MinusOneToOne),
        eye: camera.eye_position(),
        light: light_for_view(&view),
        wireframe: false,
        layers: ModelLayers::ALL,
        point_budget: usize::MAX,
    }
}

/// The picture of the default view of `scene`, `width` x `height` pixels (each clamped to
/// 1..=[`MAX_SIDE`]). Never panics and does bounded work whatever the scene holds.
pub fn render_still(scene: &Scene, width: u32, height: u32) -> StillImage {
    let (w, h) = clamp_size(width, height);
    render_frame(scene, &home_frame(scene, f64::from(w) / f64::from(h)), w, h)
}

/// The picture of `scene` seen as `frame` says. The projection must be built for
/// [`DepthRange::MinusOneToOne`]; the wireframe switch is ignored.
pub fn render_frame(scene: &Scene, frame: &ModelFrame, width: u32, height: u32) -> StillImage {
    let (w, h) = clamp_size(width, height);
    let (sw, sh) = (w as usize * SUPERSAMPLE, h as usize * SUPERSAMPLE);
    let mut plan = DrawPlan::build(scene);
    plan.sort_blended(frame.eye);
    let opaque = Seq::new(plan.opaque.iter());
    let blended_runs: Vec<Run> = plan.sorted_blended().copied().collect();
    let blended = Seq::new(blended_runs.iter());

    let textures = texels::load(scene, plan.opaque.iter().chain(&blended_runs));
    let shader = Shader::new(scene, frame, &textures, sw as i32, sh as i32);
    let ctx = Context {
        scene,
        view_proj: shader.view_proj(),
        width: sw as i32,
        height: sh as i32,
    };

    let mut bands: Vec<Band> = (0..sh)
        .step_by(BAND_ROWS)
        .map(|y| Band::new(y as i32, BAND_ROWS.min(sh - y) as i32, sw, OVERDRAW_BUDGET))
        .collect();
    let background = background_rgb();

    draw_pass(&ctx, &opaque, &mut bands, |band, batch| {
        band.draw_opaque(&shader, batch);
    });
    bands
        .par_iter_mut()
        .for_each(|band| band.shade(&shader, &opaque, background));
    let splats = points::splats(scene, frame, &shader, (sw as i32, sh as i32));
    bands
        .par_iter_mut()
        .for_each(|band| band.draw_points(&splats));
    for band in &mut bands {
        band.reset_budget(OVERDRAW_BUDGET);
    }
    draw_pass(&ctx, &blended, &mut bands, |band, batch| {
        band.draw_blended(&shader, batch);
    });

    let mut rgb = vec![0u8; w as usize * h as usize * 3];
    // Each band holds BAND_ROWS sample rows = BAND_ROWS / SUPERSAMPLE picture rows.
    rgb.par_chunks_mut(w as usize * 3 * (BAND_ROWS / SUPERSAMPLE))
        .zip(bands.par_iter())
        .for_each(|(out, band)| band.resolve(out, w as usize));
    StillImage {
        width: w,
        height: h,
        rgb,
    }
}

/// Prepares the triangles of `seq` batch by batch and lets every band draw each batch.
fn draw_pass(
    ctx: &Context,
    seq: &Seq,
    bands: &mut [Band],
    draw: impl Fn(&mut Band, &raster::Batch) + Sync,
) {
    let mut first = 0;
    while first < seq.total() {
        let last = (first + BATCH).min(seq.total());
        let batch = raster::prepare(ctx, seq, first, last);
        if !batch.is_empty() {
            bands.par_iter_mut().for_each(|band| draw(band, &batch));
        }
        first = last;
    }
}

fn clamp_size(width: u32, height: u32) -> (u32, u32) {
    (width.clamp(1, MAX_SIDE), height.clamp(1, MAX_SIDE))
}

/// The matrix that takes a position of the world to clip space, in `f64`.
fn view_proj_f64(frame: &ModelFrame) -> [f64; 16] {
    multiply(&frame.projection, &frame.view).map(f64::from)
}

/// The viewer's background as encoded bytes.
fn background_rgb() -> [u8; 3] {
    // `BACKGROUND` is already sRGB: the viewer clears to it as it is.
    BACKGROUND.map(|c| (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
}

/// Linear value to an encoded byte, as the shader's output stage does (kept here so `shade` and the
/// tests round the same way).
fn encode(c: f32) -> u8 {
    linear_to_srgb_u8(c)
}
