//! The landmark fingerprint: a spectrogram of 16 kHz mono audio, its strongest peaks, and hashes
//! of peak pairs. Two recordings of the same sound share many (hash, time difference) pairs.

use std::f32::consts::PI;
use std::sync::atomic::{AtomicBool, Ordering};

/// Sample rate the audio is decoded at.
pub const SAMPLE_RATE: usize = crate::media::tracks::pcm::SAMPLE_RATE;
const FFT: usize = 1024;
/// Samples between two frames.
pub const HOP: usize = 512;
/// Frames per second.
pub const FPS: f64 = SAMPLE_RATE as f64 / HOP as f64;
/// Spectrum bins kept: 125 Hz to 5.2 kHz.
const BIN_LO: usize = 8;
const BIN_HI: usize = 336;
const BINS: usize = BIN_HI - BIN_LO;
/// A peak is the largest value within this many frames and bins around it.
const PEAK_FRAMES: usize = 3;
const PEAK_BINS: usize = 10;
/// A peak stands at least this many dB over the median of its frame.
const PEAK_DB: f32 = 12.0;
const PEAKS_PER_FRAME: usize = 4;
/// Pairs per anchor peak, the frames ahead a partner may be and the bins it may differ by.
const FAN: usize = 5;
pub(super) const MAX_HASHES_PER_FRAME: usize = PEAKS_PER_FRAME * FAN;
const DT_MIN: u32 = 2;
const DT_MAX: u32 = 64;
const DF_MAX: i32 = 63;

/// Hashes of one stretch of audio with the frame each belongs to, in frame order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fingerprint {
    pub hashes: Vec<u32>,
    pub times: Vec<u32>,
}

impl Fingerprint {
    pub fn len(&self) -> usize {
        self.hashes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.hashes.is_empty()
    }

    /// The hashes whose frame lies in `from..to`, with frames counted from `from`.
    pub fn slice(&self, from: u32, to: u32) -> Fingerprint {
        let mut out = Fingerprint::default();
        for (&hash, &time) in self.hashes.iter().zip(&self.times) {
            if (from..to).contains(&time) {
                out.hashes.push(hash);
                out.times.push(time - from);
            }
        }
        out
    }
}

/// Fingerprints `samples`; `None` when `stop` was set meanwhile.
pub fn fingerprint(samples: &[i16], stop: &AtomicBool) -> Option<Fingerprint> {
    let spectrum = spectrogram(samples, stop)?;
    let peaks = peaks(&spectrum, stop)?;
    Some(pair_hashes(&peaks))
}

/// Frames a clip of `samples` yields.
fn frame_count(samples: usize) -> usize {
    if samples < FFT {
        0
    } else {
        1 + (samples - FFT) / HOP
    }
}

struct Fft {
    twiddle: Vec<(f32, f32)>,
    reverse: Vec<u16>,
}

impl Fft {
    fn new() -> Self {
        let twiddle = (0..FFT / 2)
            .map(|k| {
                let angle = -2.0 * std::f64::consts::PI * k as f64 / FFT as f64;
                (angle.cos() as f32, angle.sin() as f32)
            })
            .collect();
        let bits = FFT.trailing_zeros();
        let reverse = (0..FFT)
            .map(|i| (i.reverse_bits() >> (usize::BITS - bits)) as u16)
            .collect();
        Self { twiddle, reverse }
    }

    /// In-place forward transform of `re` + i `im`.
    fn run(&self, re: &mut [f32; FFT], im: &mut [f32; FFT]) {
        for (i, &j) in self.reverse.iter().enumerate() {
            let j = usize::from(j);
            if j > i {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut half = 1;
        while half < FFT {
            let step = FFT / (2 * half);
            for start in (0..FFT).step_by(2 * half) {
                for k in 0..half {
                    let (wr, wi) = self.twiddle[k * step];
                    let (a, b) = (start + k, start + k + half);
                    let tr = re[b] * wr - im[b] * wi;
                    let ti = re[b] * wi + im[b] * wr;
                    re[b] = re[a] - tr;
                    im[b] = im[a] - ti;
                    re[a] += tr;
                    im[a] += ti;
                }
            }
            half *= 2;
        }
    }
}

/// Log magnitude (dB) of bins `BIN_LO..BIN_HI`, `BINS` values per frame. Two frames share one
/// complex transform: one in the real part, one in the imaginary part.
fn spectrogram(samples: &[i16], stop: &AtomicBool) -> Option<Vec<f32>> {
    let frames = frame_count(samples.len());
    let fft = Fft::new();
    let window: Vec<f32> = (0..FFT)
        .map(|n| 0.5 - 0.5 * (2.0 * PI * n as f32 / (FFT - 1) as f32).cos())
        .collect();
    let mut out = vec![0.0f32; frames * BINS];
    let mut re = [0.0f32; FFT];
    let mut im = [0.0f32; FFT];
    for pair in (0..frames).step_by(2) {
        if pair % 512 == 0 && stop.load(Ordering::Relaxed) {
            return None;
        }
        let second = pair + 1 < frames;
        for n in 0..FFT {
            re[n] = f32::from(samples[pair * HOP + n]) / 32768.0 * window[n];
            im[n] = if second {
                f32::from(samples[(pair + 1) * HOP + n]) / 32768.0 * window[n]
            } else {
                0.0
            };
        }
        fft.run(&mut re, &mut im);
        for k in BIN_LO..BIN_HI {
            let m = FFT - k;
            // Separate the two real signals: A = (Z[k] + conj Z[N-k]) / 2, B = (Z[k] - conj Z[N-k]) / 2i.
            let (ar, ai) = ((re[k] + re[m]) / 2.0, (im[k] - im[m]) / 2.0);
            let (br, bi) = ((im[k] + im[m]) / 2.0, (re[m] - re[k]) / 2.0);
            out[pair * BINS + k - BIN_LO] = 20.0 * (ar.hypot(ai) + 1e-6).log10();
            if second {
                out[(pair + 1) * BINS + k - BIN_LO] = 20.0 * (br.hypot(bi) + 1e-6).log10();
            }
        }
    }
    Some(out)
}

/// Peaks as (frame, bin), by frame then bin.
fn peaks(spectrum: &[f32], stop: &AtomicBool) -> Option<Vec<(u32, u32)>> {
    let frames = spectrum.len() / BINS;
    let mut found = Vec::new();
    let mut scratch = [0.0f32; BINS];
    let mut frame_peaks: Vec<(f32, usize)> = Vec::new();
    for t in 0..frames {
        if t % 2048 == 0 && stop.load(Ordering::Relaxed) {
            return None;
        }
        let row = &spectrum[t * BINS..(t + 1) * BINS];
        scratch.copy_from_slice(row);
        let median = median(&mut scratch);
        let floor = median + PEAK_DB;
        frame_peaks.clear();
        for (f, &value) in row.iter().enumerate() {
            if value > floor && is_local_max(spectrum, frames, t, f, value) {
                frame_peaks.push((value, f));
            }
        }
        // The strongest ones; equal values keep the lower bin first.
        frame_peaks.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        frame_peaks.truncate(PEAKS_PER_FRAME);
        frame_peaks.sort_by_key(|p| p.1);
        found.extend(frame_peaks.iter().map(|&(_, f)| (t as u32, f as u32)));
    }
    Some(found)
}

fn median(values: &mut [f32; BINS]) -> f32 {
    let mid = BINS / 2;
    let (low, upper, _) = values.select_nth_unstable_by(mid, f32::total_cmp);
    let lower = low.iter().copied().fold(f32::MIN, f32::max);
    (lower + *upper) / 2.0
}

fn is_local_max(spectrum: &[f32], frames: usize, t: usize, f: usize, value: f32) -> bool {
    let t_range = t.saturating_sub(PEAK_FRAMES)..(t + PEAK_FRAMES + 1).min(frames);
    let f_range = f.saturating_sub(PEAK_BINS)..(f + PEAK_BINS + 1).min(BINS);
    t_range.into_iter().all(|tt| {
        spectrum[tt * BINS + f_range.start..tt * BINS + f_range.end]
            .iter()
            .all(|&v| v <= value)
    })
}

/// Pairs each peak with the next few peaks 2 to 64 frames later: 22 bits of anchor bin, bin
/// difference and frame difference.
fn pair_hashes(peaks: &[(u32, u32)]) -> Fingerprint {
    let mut out = Fingerprint::default();
    let (mut first, mut last) = (0, 0);
    for &(t, f) in peaks {
        while first < peaks.len() && peaks[first].0 < t + DT_MIN {
            first += 1;
        }
        while last < peaks.len() && peaks[last].0 <= t + DT_MAX {
            last += 1;
        }
        for &(pt, pf) in &peaks[first..(first + FAN).min(last)] {
            let df = pf as i32 - f as i32;
            if df.abs() > DF_MAX {
                continue;
            }
            let hash = (f << 13) | (((df + 64) as u32) << 6) | ((pt - t - DT_MIN) & 63);
            out.hashes.push(hash);
            out.times.push(t);
        }
    }
    out
}
