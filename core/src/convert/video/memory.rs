//! The memory SVT-AV1 takes, and how much it may work at once for it to fit.

use crate::common::memory::Memory;

#[cfg(test)]
mod tests;

/// How much SVT-AV1 works at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Threads {
    /// Its `lp`; `None` for what it chooses by itself, which is the quickest.
    pub level: Option<u8>,
    /// The bytes a whole run takes with it.
    pub memory: u64,
}

/// What a computer has for SVT-AV1.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Room {
    /// Logical processors.
    pub processors: usize,
    /// `None` when the system does not say.
    pub memory: Option<Memory>,
}

impl Room {
    pub(crate) fn now() -> Room {
        Room {
            processors: std::thread::available_parallelism().map_or(1, |n| n.get()),
            memory: Memory::now(),
        }
    }
}

/// MiB a run takes at each level from 1, at preset 8 and ten bits: whatever the size, for each million
/// pixels of the picture up to 4K, and for each beyond, its decoder included. Measured with the bundled
/// `ffmpeg` from 720p to 8K.
const TAKES: [(u64, u64, u64); 6] = [
    (320, 266, 220),
    (410, 338, 258),
    (550, 461, 386),
    (563, 635, 540),
    (666, 799, 726),
    (1894, 1167, 1167),
];
const UHD: u64 = 3840 * 2160;
/// The bytes the decoder and the scaler hold for each pixel of the source beyond those encoded, of
/// 8 bits and of more. Measured with 4K and 8K HEVC made into 1080p: 73, and from 85 to 105.
const READ: (u64, u64) = (80, 112);
/// The level it chooses by itself on up to [`FEWER`] processors, and on more: the highest it has.
const BY_ITSELF: usize = 5;
const FEWER: usize = 12;

/// What reading a `source` larger than the picture encoded takes beside what [`TAKES`] counts,
/// which is a run whose source has the size of its picture. `deep` is of more than 8 bits.
pub(super) fn reading(source: (u32, u32), encoded: (u32, u32), deep: bool) -> u64 {
    let pixels = |(width, height): (u32, u32)| u64::from(width) * u64::from(height);
    let bytes = if deep { READ.1 } else { READ.0 };
    pixels(source)
        .saturating_sub(pixels(encoded))
        .saturating_mul(bytes)
}

/// How much SVT-AV1 works at once on a picture of this size, with `read` bytes for [`reading`] a
/// larger one: `None` when the computer has too little memory for the least.
pub(super) fn threads(
    (width, height): (u32, u32),
    ten_bit: bool,
    read: u64,
    room: Room,
) -> Option<Threads> {
    let pixels = u64::from(width) * u64::from(height);
    let takes = |level: usize| {
        let (always, up_to_4k, beyond) = TAKES[level - 1];
        let by_pixels = pixels.min(UHD) * up_to_4k + pixels.saturating_sub(UHD) * beyond;
        let bytes = (always * 1_000_000 + by_pixels) * 1024 * 1024 / 1_000_000;
        // Eight bits took from 0.67 to 0.73 as much.
        let bytes = if ten_bit { bytes } else { bytes / 4 * 3 };
        bytes.saturating_add(read)
    };
    let highest = match room.processors > FEWER {
        true => TAKES.len(),
        false => BY_ITSELF,
    };
    let full = Threads {
        level: None,
        memory: takes(highest),
    };
    let Some(memory) = room.memory else {
        return Some(full);
    };
    if full.memory <= memory.free {
        return Some(full);
    }
    let fits = (1..highest)
        .rev()
        .find(|&level| takes(level) <= memory.free);
    // What other programs hold is given up for half of the computer, not for more.
    let level = fits.or_else(|| (takes(1) <= memory.total / 2).then_some(1))?;
    Some(Threads {
        level: Some(level as u8),
        memory: takes(level),
    })
}
