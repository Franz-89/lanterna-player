//! Which files of a batch are converted at the same time.

use super::plan::Lane;

#[cfg(test)]
mod tests;

/// The working memory the pictures or the GIFs being converted may take together.
const MEMORY: u64 = 1024 * 1024 * 1024;
/// The most workers for pictures and songs: more is slower.
const MOST_LIGHT: usize = 8;

/// The logical processors two videos need to be encoded by SVT-AV1 at once.
const ENOUGH_FOR_TWO: usize = 8;

/// How much of each kind of work runs at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Pictures and songs.
    pub light: usize,
    /// Videos on the graphics card up to 1080p; a larger one runs alone, as it fills the encoder.
    pub hardware: usize,
    /// Videos on the processor up to 1080p; a larger one runs alone.
    pub processor: usize,
    /// Those of them that SVT-AV1 encodes.
    pub av1: usize,
    /// Bytes of memory for these together.
    pub av1_memory: u64,
    /// Bytes of working memory for the pictures, and for the GIFs made of videos.
    pub memory: u64,
}

impl Limits {
    pub fn of_this_computer() -> Limits {
        Limits::for_processors(std::thread::available_parallelism().map_or(1, |n| n.get()))
    }

    /// The limits for `n` logical processors.
    pub fn for_processors(n: usize) -> Limits {
        Limits {
            light: (n / 2).clamp(1, MOST_LIGHT),
            hardware: 2,
            processor: 2,
            av1: if n < ENOUGH_FOR_TWO { 1 } else { 2 },
            av1_memory: u64::MAX,
            memory: MEMORY,
        }
    }
}

/// What a file asks of the computer while it is converted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Need {
    pub lane: Lane,
    /// Bytes of working memory counted against [`Limits::memory`], 0 for work that is not held to
    /// it; `None` when unknown, and the file then runs alone.
    pub memory: Option<u64>,
    /// The bytes SVT-AV1 takes, 0 for work that is not its.
    pub av1: u64,
    pub above_1080p: bool,
}

/// Which of the `waiting` files may start now, beside the `running` ones: the first one that fits
/// in the first lane that has work. Lanes do not overlap.
pub(crate) fn next(waiting: &[Need], running: &[Need], limits: &Limits) -> Option<usize> {
    let lane = match running.first() {
        Some(need) => need.lane,
        None => waiting.iter().map(|need| need.lane).min_by_key(order)?,
    };
    waiting
        .iter()
        .position(|need| need.lane == lane && fits(need, running, limits))
}

/// The place of a lane in a batch.
fn order(lane: &Lane) -> u8 {
    match lane {
        Lane::Light => 0,
        Lane::Copy => 1,
        Lane::Hardware => 2,
        Lane::Processor => 3,
    }
}

/// Whether `need` may join the `running` files of its lane.
fn fits(need: &Need, running: &[Need], limits: &Limits) -> bool {
    if running.is_empty() {
        return true;
    }
    let memory_fits = || {
        running
            .iter()
            .chain([need])
            .try_fold(0u64, |sum, need| sum.checked_add(need.memory?))
            .is_some_and(|sum| sum <= limits.memory)
    };
    let av1_fits = || {
        let others = running.iter().filter(|need| need.av1 > 0);
        let sum = others
            .clone()
            .fold(need.av1, |sum, need| sum.saturating_add(need.av1));
        need.av1 == 0 || others.count() < limits.av1 && sum <= limits.av1_memory
    };
    match need.lane {
        Lane::Light => running.len() < limits.light && memory_fits(),
        // The disk is the limit.
        Lane::Copy => false,
        Lane::Hardware | Lane::Processor => {
            let most = match need.lane {
                Lane::Hardware => limits.hardware,
                _ => limits.processor,
            };
            running.len() < most
                && memory_fits()
                && av1_fits()
                && !need.above_1080p
                && !running.iter().any(|need| need.above_1080p)
        }
    }
}
