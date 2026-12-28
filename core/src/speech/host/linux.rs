//! Linux: the servers the kernel ends with the program, and the processor facts (name, logical
//! processors, vector instructions, system memory) from `/proc`, which the Flatpak sandbox leaves
//! readable. The graphics card is read through Vulkan by [`crate::speech::hardware`].

#![allow(unsafe_code)]

use std::io;
use std::path::Path;
use std::process::{Child, Command};

use crate::common::process::pdeathsig::die_with_parent;
use crate::speech::catalog::Component;
use crate::speech::hardware::{self, Reading};
use crate::speech::model_policy::{CpuInfo, TranslationPolicy};
use crate::speech::platform::run_tar;
use crate::speech::process::{ServerLaunch, TiedChild};

/// Nothing is held: the kernel ties the server to the program.
pub type Tie = ();

/// The translation runs on the processor when the graphics card cannot hold the light model.
pub const TRANSLATION_POLICY: TranslationPolicy = TranslationPolicy::CpuFallback;

/// Starts a server that ends with the program, a crash of it included.
pub fn start_server(launch: &ServerLaunch) -> io::Result<TiedChild<Tie>> {
    let mut command = launch.command();
    die_with_parent(&mut command);
    Ok(TiedChild::new(command.spawn()?, ()))
}

/// Starts a tool that lives for a moment (ffmpeg).
pub fn start_tool(command: &mut Command) -> io::Result<Child> {
    die_with_parent(command);
    command.spawn()
}

/// The hardware of this computer and whether the answer is definitive, read once. Loads the graphics
/// driver, so call it from a worker thread; a card that cannot be listed for now is not kept as "no
/// card".
pub fn hardware() -> Reading {
    hardware::read(probe_cpu)
}

/// The memory the system can give a program now, in bytes (`MemAvailable`).
pub fn available_ram() -> u64 {
    std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|text| parse_meminfo(&text, "MemAvailable"))
        .unwrap_or(0)
}

fn probe_cpu() -> CpuInfo {
    let meminfo = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let cpuinfo = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    // SAFETY: a plain query of the number of online processors.
    let online = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) };
    CpuInfo {
        name: parse_cpu_name(&cpuinfo),
        logical: u32::try_from(online).ok().filter(|n| *n > 0).unwrap_or(1),
        avx2: has_vector_unit(),
        ram_total: parse_meminfo(&meminfo, "MemTotal").unwrap_or(0),
    }
}

#[cfg(target_arch = "x86_64")]
fn has_vector_unit() -> bool {
    std::arch::is_x86_feature_detected!("avx2")
}

/// Every 64-bit ARM processor has NEON, which the engine uses there.
#[cfg(target_arch = "aarch64")]
fn has_vector_unit() -> bool {
    true
}

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
fn has_vector_unit() -> bool {
    false
}

/// A value of `/proc/meminfo` (`MemTotal:  16384 kB`) in bytes.
fn parse_meminfo(text: &str, key: &str) -> Option<u64> {
    text.lines().find_map(|line| {
        let (name, rest) = line.split_once(':')?;
        if name.trim() != key {
            return None;
        }
        let mut parts = rest.split_whitespace();
        let value: u64 = parts.next()?.parse().ok()?;
        let unit = match parts.next() {
            Some("kB") | None => 1024,
            Some("mB") | Some("MB") => 1024 * 1024,
            Some(_) => return None,
        };
        value.checked_mul(unit)
    })
}

/// The processor's name from `/proc/cpuinfo`: the model name on x86, the model or hardware name
/// where ARM gives one, otherwise the ARM implementer and part numbers that identify the core.
fn parse_cpu_name(text: &str) -> String {
    let field = |key: &str| {
        text.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            (name.trim().eq_ignore_ascii_case(key))
                .then(|| value.trim().to_string())
                .filter(|v| !v.is_empty())
        })
    };
    for key in ["model name", "Model", "Hardware", "cpu model"] {
        if let Some(name) = field(key) {
            return name;
        }
    }
    match (field("CPU implementer"), field("CPU part")) {
        (Some(implementer), Some(part)) => format!("ARM {implementer} {part}"),
        _ => "Unknown processor".to_string(),
    }
}

/// Unpacks `archive` into the empty folder `staging`.
pub fn unpack(archive: &Path, staging: &Path) -> Result<(), String> {
    run_tar(Command::new("tar"), archive, staging)
}

/// The archives of this system bring all they need.
pub fn unpacked(_component: &Component, _target: &Path) {}

#[cfg(test)]
mod tests;
