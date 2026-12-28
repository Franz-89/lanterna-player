use super::*;
use crate::speech::model_policy::{GIB, Gpu};

fn cpu() -> CpuInfo {
    CpuInfo {
        name: "Test CPU".into(),
        logical: 12,
        avx2: true,
        ram_total: 16 * GIB,
    }
}

fn card() -> GpuInfo {
    GpuInfo {
        kind: Gpu::Discrete,
        name: "RX 6700 XT".into(),
        vram: 12 * GIB,
        index: 0,
    }
}

/// Reads through `cache` with a loader that gives `answers` in turn, and says how often it was asked.
fn read_with(cache: &Cache, answers: &[VulkanProbe]) -> (Reading, usize) {
    let mut asked = 0;
    let reading = cache.read(
        cpu,
        || {
            asked += 1;
            answers[asked - 1].clone()
        },
        Duration::ZERO,
    );
    (reading, asked)
}

#[test]
fn a_computer_without_a_loader_is_known_at_once_and_keeps_the_processor() {
    let cache = Cache::default();
    assert_eq!(cache.known(), None);
    assert_eq!(
        probe_vulkan("lanterna-no-such-vulkan"),
        VulkanProbe::NoLoader
    );
    let (reading, asked) = read_with(&cache, &[VulkanProbe::NoLoader]);
    assert!(reading.definitive && asked == 1);
    assert_eq!(reading.hardware.gpu, GpuInfo::none());
    assert_eq!(reading.hardware.cpu, cpu());
    assert_eq!(cache.known(), Some(reading.hardware));
}

#[test]
fn a_failed_first_ask_does_not_decide_the_answer_and_the_answer_is_kept() {
    let none = || VulkanProbe::Listed(GpuInfo::none());
    let cache = Cache::default();
    let (reading, asked) = read_with(&cache, &[none(), VulkanProbe::Listed(card())]);
    assert!(reading.definitive && asked == 2);
    assert_eq!(reading.hardware.gpu, card());
    let (again, asked) = read_with(&cache, &[]);
    assert_eq!((again, asked), (reading, 0), "read once");
    // No card after every ask is an answer too.
    let (reading, asked) = read_with(&Cache::default(), &[none(), none(), none()]);
    assert!(reading.definitive && asked == 3);
    assert_eq!(reading.hardware.gpu, GpuInfo::none());
}

#[test]
fn a_card_that_cannot_be_listed_now_is_not_taken_for_none() {
    let retry = || VulkanProbe::Retryable;
    let cache = Cache::default();
    let (reading, asked) = read_with(&cache, &[retry(), retry(), retry()]);
    assert!(!reading.definitive && asked == 3);
    assert_eq!(reading.hardware.gpu, GpuInfo::none());
    assert_eq!(reading.hardware.cpu, cpu(), "the processor path is there");
    assert_eq!(cache.known(), None);
    // The next reading finds it.
    let (reading, _) = read_with(&cache, &[VulkanProbe::Listed(card())]);
    assert!(reading.definitive && reading.hardware.gpu == card());
}

#[test]
fn the_background_reading_is_repeated_until_definitive_and_then_gives_the_last_answer() {
    let reading = |gpu: GpuInfo, definitive| Reading {
        hardware: Arc::new(Hardware { gpu, cpu: cpu() }),
        definitive,
    };
    let mut calls = 0;
    let found = read_until_definitive(
        5,
        Duration::ZERO,
        || false,
        || {
            calls += 1;
            if calls < 3 {
                reading(GpuInfo::none(), false)
            } else {
                reading(card(), true)
            }
        },
    );
    assert_eq!((found, calls), (reading(card(), true), 3));
    let mut calls = 0;
    let last = read_until_definitive(
        4,
        Duration::ZERO,
        || false,
        || {
            calls += 1;
            reading(GpuInfo::none(), false)
        },
    );
    assert_eq!((last, calls), (reading(GpuInfo::none(), false), 4));
}

#[test]
fn a_stop_ends_the_wait_for_the_card() {
    let calls = std::cell::Cell::new(0);
    let began = std::time::Instant::now();
    let answer = read_until_definitive(
        6,
        Duration::from_secs(60),
        || calls.get() > 0,
        || {
            calls.set(calls.get() + 1);
            Reading {
                hardware: Arc::new(Hardware {
                    gpu: GpuInfo::none(),
                    cpu: cpu(),
                }),
                definitive: false,
            }
        },
    );
    assert!(!answer.definitive && calls.get() == 1);
    assert!(began.elapsed() < Duration::from_secs(30));
}

#[test]
fn this_computer_is_read_once() {
    // Not the shared one, which would keep this processor for the tests of the real one.
    let cache = Cache::default();
    let read = |cpu: fn() -> CpuInfo| cache.read(cpu, || probe_vulkan(LOADER), PROBE_PAUSE);
    let first = read(cpu);
    if first.definitive {
        assert_eq!(first.hardware, read(|| unreachable!("kept")).hardware);
    }
}
