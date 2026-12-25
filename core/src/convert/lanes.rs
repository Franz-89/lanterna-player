//! Which files of a batch are converted at the same time.

use super::plan::Lane;
use crate::common::memory;

#[cfg(test)]
mod tests;

const GIB: u64 = 1024 * 1024 * 1024;
/// The most workers for pictures and songs: more is slower.
const MOST_LIGHT: usize = 8;

/// How much of each kind of work runs at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Pictures and songs.
    pub light: usize,
    /// Videos on the graphics card.
    pub hardware: usize,
    /// Videos on the processor up to 1080p; a larger one runs alone.
    pub processor: usize,
    /// Bytes of working memory for the pictures.
    pub memory: u64,
}

/// The memory the pictures may take on a PC with `total` bytes of which `free` are free: an
/// eighth of it, from 1 to 4 GiB, and not over half of what is free unless that is under 1 GiB.
/// What the system does not say counts as 1 GiB.
fn budget(total: Option<u64>, free: Option<u64>) -> u64 {
    let (Some(total), Some(free)) = (total, free) else {
        return GIB;
    };
    (total / 8).clamp(GIB, 4 * GIB).min((free / 2).max(GIB))
}

impl Limits {
    /// The limits of this computer, with the memory `budget` gives for what is free now.
    pub fn of_this_computer() -> Limits {
        let processors = std::thread::available_parallelism().map_or(1, |n| n.get());
        Limits {
            memory: budget(memory::physical(), memory::free()),
            ..Limits::for_processors(processors)
        }
    }

    /// The limits for `n` logical processors, with 1 GiB for the pictures.
    pub fn for_processors(n: usize) -> Limits {
        Limits {
            light: (n / 2).clamp(1, MOST_LIGHT),
            hardware: 2,
            processor: 2,
            memory: GIB,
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
    match need.lane {
        Lane::Light => {
            running.len() < limits.light
                && running
                    .iter()
                    .chain([need])
                    .try_fold(0u64, |sum, need| sum.checked_add(need.memory?))
                    .is_some_and(|sum| sum <= limits.memory)
        }
        // The disk is the limit.
        Lane::Copy => false,
        Lane::Hardware => running.len() < limits.hardware,
        Lane::Processor => {
            running.len() < limits.processor
                && !need.above_1080p
                && !running.iter().any(|need| need.above_1080p)
        }
    }
}
