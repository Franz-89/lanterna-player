//! HDR brought to normal colours for what has no other: a table of them, which the `lut3d` filter of
//! `ffmpeg` reads. The bundled build has no `zscale` or `libplacebo`, and the scaler clips what is
//! above reference white or dims the whole picture.
//!
//! The table goes from the signal of BT.2020 with PQ or HLG to that of BT.709 with a gamma of
//! 2.2, which libmpv encodes its normal colours with: light (HLG with its OOTF for a screen of
//! 1000 nits), the primaries, where what BT.709 has less than none of is left out, then the tone
//! curve of BT.2390 with [`WHITE`] as the brightest. The curve is that of the brightest of red,
//! green and blue, and all three are dimmed alike: greys follow their luminance, and a colour
//! keeps its hue. On the luminance, a bright red or blue would turn pale to fit; with the
//! saturation reduced in place of the cut, pure reds and greens would take on blue. The player
//! adapts its curve to each frame, which a table cannot do.

use std::fmt::Write;
use std::path::Path;

use crate::image::pq::{pq_nits, pq_signal};

/// The nits that become the white of normal colours: the middle of what suits scenes that peak
/// between 400 and 1000. With reference white (203) the highlights would be brighter than the
/// player shows them.
const WHITE: f64 = 300.0;
/// Reference white of HDR: a file that says its pictures go no brighter than this or more is taken
/// at its word.
const REFERENCE_WHITE: f64 = 203.0;
/// The screen HLG is shown on, and the peak of a PQ file that says none.
const USUAL_PEAK: u16 = 1000;
/// Points of the table along each of red, green and blue.
const STEPS: usize = 65;
/// Luminance of the primaries of BT.2020.
const LUMA_2020: [f64; 3] = [0.2627, 0.6780, 0.0593];
/// BT.2020 to BT.709, in linear light (ITU-R BT.2407).
const TO_709: [[f64; 3]; 3] = [
    [1.6605, -0.5876, -0.0728],
    [-0.1246, 1.1329, -0.0083],
    [-0.0182, -0.1006, 1.1187],
];

/// The curve of the signal of an HDR video.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Curve {
    Pq,
    Hlg,
}

/// The HDR a video is brought from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tone {
    pub curve: Curve,
    /// The brightest its pictures go, in nits.
    pub peak: u16,
}

impl Tone {
    /// `said` is the peak the file says for its mastering, as libmpv reports it, which is 10000 for
    /// one that says nothing.
    pub fn of(curve: Curve, said: Option<u32>) -> Tone {
        let peak = said
            .filter(|&nits| {
                curve == Curve::Pq && f64::from(nits) >= REFERENCE_WHITE && nits < 10_000
            })
            .and_then(|nits| u16::try_from(nits).ok())
            .unwrap_or(USUAL_PEAK);
        Tone { curve, peak }
    }

    /// The light in nits of a signal from 0 to 1.
    fn light(self, signal: [f64; 3]) -> [f64; 3] {
        match self.curve {
            Curve::Pq => signal.map(pq_nits),
            Curve::Hlg => {
                const A: f64 = 0.178_832_77;
                const B: f64 = 0.284_668_92;
                const C: f64 = 0.559_910_73;
                let scene = signal.map(|s| match s <= 0.5 {
                    true => s * s / 3.0,
                    false => (((s - C) / A).exp() + B) / 12.0,
                });
                // The OOTF of a screen of 1000 nits.
                let all = luminance(scene).powf(0.2);
                scene.map(|light| f64::from(USUAL_PEAK) * all * light)
            }
        }
    }

    /// The nits shown for `nits`: the EETF of BT.2390, from the peak to [`WHITE`].
    fn mapped(self, nits: f64) -> f64 {
        let top = pq_signal(f64::from(self.peak));
        let white = pq_signal(WHITE) / top;
        if white >= 1.0 {
            return nits.min(WHITE);
        }
        let signal = (pq_signal(nits) / top).min(1.0);
        let knee = 1.5 * white - 0.5;
        if signal < knee {
            return nits;
        }
        let t = (signal - knee) / (1.0 - knee);
        let (t2, t3) = (t * t, t * t * t);
        let bent = (2.0 * t3 - 3.0 * t2 + 1.0) * knee
            + (t3 - 2.0 * t2 + t) * (1.0 - knee)
            + (-2.0 * t3 + 3.0 * t2) * white;
        pq_nits(bent * top)
    }

    /// The red, green and blue of normal colours, from 0 to 1, for those of the video.
    pub fn sdr(self, signal: [f64; 3]) -> [f64; 3] {
        let light = self.light(signal);
        let narrow = TO_709.map(|row| {
            let channel: f64 = row.iter().zip(light).map(|(m, c)| m * c).sum();
            channel.max(0.0)
        });
        let brightest = narrow.into_iter().fold(0.0, f64::max);
        if brightest <= 0.0 {
            return [0.0; 3];
        }
        let dimmed = self.mapped(brightest).min(WHITE) / brightest;
        narrow.map(|channel| gamma((channel * dimmed / WHITE).clamp(0.0, 1.0)))
    }

    /// The table, as a `.cube` file.
    pub fn cube(self) -> String {
        let mut cube = String::with_capacity(STEPS * STEPS * STEPS * 27);
        let _ = writeln!(cube, "LUT_3D_SIZE {STEPS}");
        let step = |n: usize| n as f64 / (STEPS - 1) as f64;
        for blue in 0..STEPS {
            for green in 0..STEPS {
                for red in 0..STEPS {
                    let [r, g, b] = self.sdr([step(red), step(green), step(blue)]);
                    let _ = writeln!(cube, "{r:.6} {g:.6} {b:.6}");
                }
            }
        }
        cube
    }
}

fn luminance(light: [f64; 3]) -> f64 {
    LUMA_2020.iter().zip(light).map(|(k, c)| k * c).sum()
}

/// Linear light to signal.
fn gamma(light: f64) -> f64 {
    light.powf(1.0 / 2.2)
}

/// The filter that applies the table in the file `cube`.
pub(super) fn lut(cube: &Path) -> String {
    let mut path = cube.to_string_lossy().into_owned();
    if cfg!(windows) {
        path = path.replace('\\', "/");
    }
    // Once for the value of the option, then once more for the graph around it.
    let value = escaped(&path, &['\\', '\'', ':']);
    let graph = escaped(&value, &['\\', '\'', '[', ']', ',', ';']);
    format!("lut3d=file={graph}:interp=tetrahedral")
}

/// `text` with a backslash before each of `special`.
fn escaped(text: &str, special: &[char]) -> String {
    text.chars()
        .flat_map(|letter| {
            let slash = special.contains(&letter).then_some('\\');
            slash.into_iter().chain([letter])
        })
        .collect()
}

#[cfg(test)]
mod tests;
