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

/// MiB a run takes at each level from 1, at preset 8 and ten bits: whatever the size, and for a million
/// pixels of the picture, its decoder included. Measured with the bundled `ffmpeg` from 720p to 8K.
const TAKES: [(u64, u64); 6] = [
    (307, 266),
    (358, 338),
    (512, 461),
    (563, 635),
    (666, 799),
    (1894, 1167),
];
/// The level it chooses by itself on up to [`FEWER`] processors, and on more: the highest it has.
const BY_ITSELF: usize = 5;
const FEWER: usize = 12;

/// How much SVT-AV1 works at once on a picture of this size: `None` when the computer has too little
/// memory for the least.
pub(super) fn threads((width, height): (u32, u32), ten_bit: bool, room: Room) -> Option<Threads> {
    let pixels = u64::from(width) * u64::from(height);
    let takes = |level: usize| {
        let (always, by_pixels) = TAKES[level - 1];
        let bytes = always * 1024 * 1024 + pixels * by_pixels * 1024 * 1024 / 1_000_000;
        // Eight bits took from 0.67 to 0.73 as much.
        if ten_bit { bytes } else { bytes / 4 * 3 }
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
