//! The PQ curve (SMPTE ST 2084) and the code points of a BT.2020 PQ picture, shared by everything
//! that writes an HDR PNG or brings HDR to normal colours.

/// `cICP` of BT.2020 primaries, PQ transfer, identity matrix, full range.
pub(crate) const CICP_BT2020_PQ: [u8; 4] = [9, 16, 0, 1];

/// The nits PQ 1.0 stands for.
pub(crate) const PQ_PEAK_NITS: f64 = 10_000.0;

const PQ_M1: f64 = 0.159_301_757_812_5;
const PQ_M2: f64 = 78.843_75;
const PQ_C1: f64 = 0.835_937_5;
const PQ_C2: f64 = 18.851_562_5;
const PQ_C3: f64 = 18.687_5;

/// The signal (0 to 1) PQ gives to `nits`.
pub(crate) fn pq_signal(nits: f64) -> f64 {
    let y = (nits / PQ_PEAK_NITS).clamp(0.0, 1.0);
    let p = y.powf(PQ_M1);
    ((PQ_C1 + PQ_C2 * p) / (1.0 + PQ_C3 * p)).powf(PQ_M2)
}

/// The nits a PQ `signal` (0 to 1) stands for.
pub(crate) fn pq_nits(signal: f64) -> f64 {
    let p = signal.clamp(0.0, 1.0).powf(1.0 / PQ_M2);
    ((p - PQ_C1).max(0.0) / (PQ_C2 - PQ_C3 * p)).powf(1.0 / PQ_M1) * PQ_PEAK_NITS
}

/// The PQ curve of `nits` as a 16 bit code (the Windows conversion and the tests use it).
#[cfg(any(windows, test))]
pub(crate) fn pq_code(nits: f32) -> u16 {
    (pq_signal(f64::from(nits)) * 65_535.0).round() as u16
}
