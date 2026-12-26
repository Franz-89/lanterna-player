//! Which files of a batch are converted at the same time.

use super::plan::Lane;
use crate::common::memory::Memory;

#[cfg(test)]
mod tests;

const GIB: u64 = 1024 * 1024 * 1024;
/// The working memory the GIFs being made of videos may take together.
const GIFS: u64 = GIB;
/// The most workers for pictures and songs: a caution, not a measure, as no computer with more
/// than 12 logical processors was tried.
const MOST_LIGHT: usize = 32;
/// What a video may hold while it is read, rounded up from one of 8K in HEVC, 194 MiB; one of 4K
/// takes 65.
const VIDEO_READ: u64 = 200 * 1024 * 1024;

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
    /// Bytes of working memory for the pictures; it also sets how many videos are read at once.
    pub memory: u64,
    /// Bytes of working memory for the GIFs made of videos.
    pub gif_memory: u64,
}

/// The memory the pictures may take on a computer with this much: an eighth of it, from 1 to 4 GiB,
/// and not over half of what is free unless that is under 1 GiB. It is 1 GiB when the system does
/// not say.
fn budget(memory: Option<Memory>) -> u64 {
    let Some(Memory { total, free }) = memory else {
        return GIB;
    };
    (total / 8).clamp(GIB, 4 * GIB).min((free / 2).max(GIB))
}

impl Limits {
    /// The limits of this computer, with the memory `budget` gives for what is free now.
    pub fn of_this_computer() -> Limits {
        let processors = std::thread::available_parallelism().map_or(1, |n| n.get());
        Limits {
            memory: budget(Memory::now()),
            ..Limits::for_processors(processors)
        }
    }

    /// The limits for `n` logical processors, with 1 GiB for the pictures.
    pub fn for_processors(n: usize) -> Limits {
        Limits {
            // A sixth of the processors, and at least one, is left to the rest of the computer.
            light: n.saturating_sub((n / 6).max(1)).clamp(1, MOST_LIGHT),
            hardware: 2,
            processor: 2,
            av1: if n < ENOUGH_FOR_TWO { 1 } else { 2 },
            av1_memory: u64::MAX,
            memory: GIB,
            gif_memory: GIFS,
        }
    }

    /// How many videos may be read at once, within the memory of the pictures.
    pub(crate) fn video_reads(&self) -> usize {
        let fit = usize::try_from(self.memory / VIDEO_READ).unwrap_or(usize::MAX);
        fit.min(self.light).max(1)
    }
}

/// What a file asks of the computer while it is converted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Need {
    pub lane: Lane,
    /// Bytes of working memory counted against [`Limits::memory`], or [`Limits::gif_memory`] for a
    /// GIF of a video; 0 for work that is held to neither. `None` when unknown, and the file then
    /// runs alone.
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
    let memory_fits = |limit: u64| {
        running
            .iter()
            .chain([need])
            .try_fold(0u64, |sum, need| sum.checked_add(need.memory?))
            .is_some_and(|sum| sum <= limit)
    };
    let av1_fits = || {
        let others = running.iter().filter(|need| need.av1 > 0);
        let sum = others
            .clone()
            .fold(need.av1, |sum, need| sum.saturating_add(need.av1));
        need.av1 == 0 || others.count() < limits.av1 && sum <= limits.av1_memory
    };
    match need.lane {
        Lane::Light => running.len() < limits.light && memory_fits(limits.memory),
        // The disk is the limit.
        Lane::Copy => false,
        Lane::Hardware | Lane::Processor => {
            let most = match need.lane {
                Lane::Hardware => limits.hardware,
                _ => limits.processor,
            };
            running.len() < most
                && memory_fits(limits.gif_memory)
                && av1_fits()
                && !need.above_1080p
                && !running.iter().any(|need| need.above_1080p)
        }
    }
}
