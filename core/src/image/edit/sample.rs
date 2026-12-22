//! Bicubic sampling of a picture at a position between pixels (used when straightening).

use super::pixels::Sample;

/// Catmull-Rom weights of the four pixels around a position, `t` in 0..1 past the second one.
fn weights(t: f32) -> [f32; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [
        0.5 * (-t3 + 2.0 * t2 - t),
        0.5 * (3.0 * t3 - 5.0 * t2 + 2.0),
        0.5 * (-3.0 * t3 + 4.0 * t2 + t),
        0.5 * (t3 - t2),
    ]
}

/// The channels (up to 4) of `data` (`width` x `height` pixels of `channels` samples) at `(x, y)`,
/// in pixels with the centre of pixel `i` at `i + 0.5`. Beyond the edge the edge pixels repeat.
pub(super) fn bicubic<T: Sample>(
    data: &[T],
    (width, height): (usize, usize),
    channels: usize,
    (x, y): (f64, f64),
) -> [f32; 4] {
    let (u, v) = (x as f32 - 0.5, y as f32 - 0.5);
    let (fu, fv) = (u.floor(), v.floor());
    let (wx, wy) = (weights(u - fu), weights(v - fv));
    let (iu, iv) = (fu as i64, fv as i64);
    let mut out = [0.0f32; 4];
    for (j, wy) in wy.iter().enumerate() {
        let row = (iv + j as i64 - 1).clamp(0, height as i64 - 1) as usize;
        for (i, wx) in wx.iter().enumerate() {
            let col = (iu + i as i64 - 1).clamp(0, width as i64 - 1) as usize;
            let at = (row * width + col) * channels;
            let weight = wx * wy;
            for (c, o) in out.iter_mut().enumerate().take(channels) {
                *o += weight * data[at + c].get();
            }
        }
    }
    out.map(|v| v.clamp(0.0, 1.0))
}
