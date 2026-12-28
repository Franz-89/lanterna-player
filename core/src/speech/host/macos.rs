//! The Mac: servers watched by a small shell so that they end with the program, and what the Mac
//! offers the engines. They run on Metal. Every Apple Silicon Mac has one GPU that shares the memory
//! of the whole machine (no separate card with its own memory), so "graphics memory" here is the part
//! of the RAM the GPU may use. An Intel Mac has no engine to download and answers "none".
//!
//! The probe is two `sysctl` reads, instant and the same for the whole session. Windows and Linux
//! also read the processor (logical cores, AVX2, free RAM) to allow translation on the processor
//! with a calibration run; the Mac has no engine that runs without Metal, so none of that is read
//! here.

#![allow(unsafe_code)]

use std::ffi::CString;
use std::io;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, OnceLock};

use crate::speech::catalog::Component;
use crate::speech::hardware::Reading;
use crate::speech::model_policy::{
    CpuInfo, DebugOverrides, Gpu, GpuInfo, Hardware, TranslationPolicy, apply,
};
use crate::speech::platform::run_tar;
use crate::speech::process::{ServerLaunch, TiedChild};

/// Nothing is held: a watchdog ties the server to the program.
pub type Tie = ();

/// The Mac only ever uses its graphics card.
pub const TRANSLATION_POLICY: TranslationPolicy = TranslationPolicy::GpuOnly;

/// When the process `pid` started, as `ps` words it (one-second resolution), or `None` when there is
/// no such process. A pid that was reused by another process has another start time.
fn process_start(pid: u32) -> Option<String> {
    let out = Command::new("/bin/ps")
        .args(["-o", "lstart=", "-p", &pid.to_string()])
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    // Only the line end goes: `ps` pads the text, and the shell's command substitution keeps the padding.
    let text = String::from_utf8_lossy(&out.stdout)
        .trim_end_matches(['\n', '\r'])
        .to_string();
    (out.status.success() && !text.trim().is_empty()).then_some(text)
}

/// The shell script of the watchdog: waits until Lanterna (`parent`) or the child is gone, then kills
/// the child with SIGKILL, but only while `child` still is the process that started at `start`. A pid
/// that was reused by an unrelated process is left alone, and the loop ends when it notices.
fn watchdog_script(parent: u32, child: u32, start: &str) -> String {
    let same = format!("[ \"$(LC_ALL=C /bin/ps -o lstart= -p {child} 2>/dev/null)\" = '{start}' ]");
    format!(
        "while kill -0 {parent} 2>/dev/null && {same}; do sleep 1; done; {same} && kill -9 {child} 2>/dev/null"
    )
}

/// Runs `script` in a group of its own: Ctrl+C in a terminal, or closing it, signals the group of
/// the program, and the watchdog is there for when the program has gone.
fn watchdog(script: &str) -> io::Result<Child> {
    Command::new("/bin/sh")
        .arg("-c")
        .arg(script)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
}

/// Makes a child end with Lanterna, so that a crash or a forced quit cannot leave a server behind. macOS has no "die with the parent" flag: a small watchdog shell, detached from the
/// app, kills the child as soon as Lanterna is gone.
fn die_with_parent(child: &Child) {
    let Some(start) = process_start(child.id()) else {
        // Already gone: nothing to watch, and its pid may be reused at any time.
        return;
    };
    let script = watchdog_script(std::process::id(), child.id(), &start);
    let _ = watchdog(&script).map(|mut watchdog| {
        // Reaped once it ends; it only ends after the child or Lanterna is gone.
        let _ = std::thread::Builder::new()
            .name("lanterna-speech-watchdog".into())
            .spawn(move || {
                let _ = watchdog.wait();
            });
    });
}

/// Starts a server that ends with the program, a crash of it included. The variables of the launch
/// pick a Vulkan device: the engines here run on Metal, so the server gets the environment of the
/// program as it is.
pub fn start_server(launch: &ServerLaunch) -> io::Result<TiedChild<Tie>> {
    let launch = ServerLaunch {
        envs: &[],
        ..*launch
    };
    let child = launch.command().spawn()?;
    die_with_parent(&child);
    Ok(TiedChild::new(child, ()))
}

/// Starts a tool that lives for a moment (ffmpeg). A chunk takes seconds and ends when its pipe
/// closes: no watchdog is needed.
pub fn start_tool(command: &mut Command) -> io::Result<Child> {
    command.spawn()
}

/// The part of the RAM Metal lets the GPU keep resident. Metal reports `recommendedMaxWorkingSetSize`:
/// two thirds of the RAM on the smaller Macs and up to three quarters on the biggest ones. Two thirds
/// is the lower of the two, so a choice made from it never asks for more than the GPU has.
pub fn gpu_budget(ram_total: u64) -> u64 {
    ram_total / 3 * 2
}

/// The facts of an Apple Silicon (`apple`) or Intel Mac with `ram_total` bytes of RAM. The processor
/// is only named: the translation engine of the Mac has no path on it.
pub fn hardware_from(apple_silicon: bool, name: String, ram_total: u64) -> Hardware {
    let gpu = if apple_silicon {
        GpuInfo {
            kind: Gpu::Discrete,
            name: name.clone(),
            vram: gpu_budget(ram_total),
            index: 0,
        }
    } else {
        GpuInfo::none()
    };
    Hardware {
        gpu,
        cpu: CpuInfo {
            name,
            logical: 0,
            avx2: false,
            ram_total,
        },
    }
}

fn sysctl_u64(name: &str) -> Option<u64> {
    let name = CString::new(name).ok()?;
    let mut value: u64 = 0;
    let mut size = std::mem::size_of::<u64>();
    // SAFETY: `name` is NUL-terminated, `value` and `size` describe a writable 8-byte buffer.
    let status = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            (&raw mut value).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    (status == 0 && size == std::mem::size_of::<u64>()).then_some(value)
}

fn sysctl_string(name: &str) -> Option<String> {
    let name = CString::new(name).ok()?;
    let mut size = 0usize;
    // SAFETY: the first call only asks for the size of the value.
    let status = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if status != 0 || size == 0 {
        return None;
    }
    let mut buf = vec![0u8; size];
    // SAFETY: `buf` has the `size` bytes the first call asked for.
    let status = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            buf.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if status != 0 {
        return None;
    }
    buf.truncate(size);
    while buf.last() == Some(&0) {
        buf.pop();
    }
    String::from_utf8(buf).ok()
}

/// Reads this Mac. Not cached: see [`hardware`].
fn probe() -> Hardware {
    let ram_total = sysctl_u64("hw.memsize").unwrap_or(0);
    let name = sysctl_string("machdep.cpu.brand_string").unwrap_or_default();
    hardware_from(cfg!(target_arch = "aarch64"), name, ram_total)
}

/// This Mac, read once for the session, and always definitive. A debug build applies the overrides,
/// to look at the settings of a smaller Mac or an Intel one without having it:
/// `LANTERNA_DEBUG_NO_GPU=1` and `LANTERNA_DEBUG_VRAM_GIB=<n>`.
pub fn hardware() -> Reading {
    static HARDWARE: OnceLock<Arc<Hardware>> = OnceLock::new();
    Reading {
        hardware: Arc::clone(
            HARDWARE.get_or_init(|| Arc::new(apply(&DebugOverrides::from_env(), &probe()))),
        ),
        definitive: true,
    }
}

/// Only the processor path of the translation asks, and the Mac has none.
pub fn available_ram() -> u64 {
    0
}

/// Unpacks `archive` into the empty folder `staging`.
pub fn unpack(archive: &Path, staging: &Path) -> Result<(), String> {
    run_tar(Command::new("tar"), archive, staging)
}

/// The archives of this system bring all they need.
pub fn unpacked(_component: &Component, _target: &Path) {}

#[cfg(test)]
mod tests;
