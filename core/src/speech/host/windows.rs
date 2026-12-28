//! Windows: the servers in a job object that dies with the program, `ffmpeg` in one job for the
//! whole session, the processor facts from the system, its `tar.exe` and the licence the llama.cpp
//! archive lacks. The graphics card is read through Vulkan by [`crate::speech::hardware`].

#![allow(unsafe_code)]

use std::io;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::OnceLock;

use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, IsProcessorFeaturePresent, PF_AVX2_INSTRUCTIONS_AVAILABLE,
};
use windows::core::w;

use crate::speech::catalog::{Component, ComponentKind};
use crate::speech::hardware::{self, Reading};
use crate::speech::model_policy::{CpuInfo, TranslationPolicy};
use crate::speech::platform::run_tar;
use crate::speech::process::{ServerLaunch, TiedChild};

/// What ties a server to the program.
pub type Tie = Job;

/// The translation runs on the processor when the graphics card cannot hold the light model.
pub const TRANSLATION_POLICY: TranslationPolicy = TranslationPolicy::CpuFallback;

/// A job object whose processes are all killed when the last handle closes, so a crash of
/// Lanterna cannot leave a server behind.
pub struct Job(HANDLE);

// SAFETY: a job handle is a plain kernel handle usable from any thread.
unsafe impl Send for Job {}
// SAFETY: as above; a shared job is only read.
unsafe impl Sync for Job {}

impl Job {
    fn new_kill_on_close() -> io::Result<Job> {
        // SAFETY: a fresh unnamed job; the handle is owned by the returned value.
        unsafe {
            let handle = CreateJobObjectW(None, None).map_err(io::Error::other)?;
            let job = Job(handle);
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
            .map_err(io::Error::other)?;
            Ok(job)
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: terminating and closing the handle this value owns; the limit also kills on close.
        unsafe {
            let _ = TerminateJobObject(self.0, 1);
            let _ = CloseHandle(self.0);
        }
    }
}

#[link(name = "ntdll")]
unsafe extern "system" {
    /// Resumes every thread of a process (the counterpart of creating it suspended).
    fn NtResumeProcess(process: HANDLE) -> i32;
}

/// Puts the (suspended) `child` into `job` and lets it run. When that fails the child is killed: a
/// process that is not in the job would outlive a crash of the program.
fn join_job_and_resume(child: &mut Child, job: HANDLE) -> io::Result<()> {
    let process = HANDLE(child.as_raw_handle());
    // SAFETY: the process handle is valid for as long as `child` lives; the job handle is the caller's.
    let joined = unsafe { AssignProcessToJobObject(job, process) }.map_err(io::Error::other);
    // SAFETY: as above; the process was created suspended and nothing else resumes it.
    let resumed = joined.and_then(|()| match unsafe { NtResumeProcess(process) } {
        status if status >= 0 => Ok(()),
        status => Err(io::Error::other(format!(
            "NtResumeProcess failed: 0x{status:08x}"
        ))),
    });
    if resumed.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    resumed
}

/// Starts the prepared `command` hidden, inside a kill-on-close job of its own.
fn start_in_job(mut command: Command) -> io::Result<TiedChild<Job>> {
    let job = Job::new_kill_on_close()?;
    // Suspended until it is in the job, so that it never runs outside it.
    let mut child = command
        .creation_flags(CREATE_NO_WINDOW.0 | CREATE_SUSPENDED.0)
        .spawn()?;
    join_job_and_resume(&mut child, job.0)?;
    Ok(TiedChild::new(child, job))
}

/// Starts a server that ends with the program, a crash of it included.
pub fn start_server(launch: &ServerLaunch) -> io::Result<TiedChild<Tie>> {
    start_in_job(launch.command())
}

/// Starts a tool that lives for a moment (ffmpeg), without a console window.
pub fn start_tool(command: &mut Command) -> io::Result<Child> {
    command.creation_flags(CREATE_NO_WINDOW.0).spawn()
}

/// The job of the shared `ffmpeg` children. Never closed: it lives as long as the process, and the end
/// of the process is what kills them, so that no `ffmpeg.exe` stays running from the install folder.
static FFMPEG_JOB: OnceLock<Option<Job>> = OnceLock::new();

/// Puts a freshly spawned ffmpeg child into the job. A failure is logged.
fn join_ffmpeg_job(child: &Child) {
    let Some(job) = FFMPEG_JOB.get_or_init(|| Job::new_kill_on_close().ok()) else {
        log::warn!("cannot create the job object for ffmpeg");
        return;
    };
    // SAFETY: the process handle is valid while `child` lives; the job handle is never closed.
    if let Err(e) = unsafe { AssignProcessToJobObject(job.0, HANDLE(child.as_raw_handle())) } {
        log::warn!("cannot put ffmpeg in the job object: {e}");
    }
}

/// Ties every `ffmpeg` of the shared launcher to the program; call it once at startup.
pub fn tie_children() {
    crate::cast::children::set_child_hook(join_ffmpeg_job);
}

/// The hardware of this PC and whether the answer is definitive, read once. Loads the graphics
/// driver, so call it from a worker thread; a card that cannot be listed for now is not kept as "no
/// card", and the processor path is provisional.
pub fn hardware() -> Reading {
    hardware::read(probe_cpu)
}

/// Currently available physical memory in bytes, read again on every call.
pub fn available_ram() -> u64 {
    memory_status().map_or(0, |m| m.ullAvailPhys)
}

fn probe_cpu() -> CpuInfo {
    let logical = std::thread::available_parallelism()
        .map(|n| u32::try_from(n.get()).unwrap_or(u32::MAX))
        .unwrap_or(1);
    // SAFETY: pure query of a documented processor feature flag.
    let avx2 = unsafe { IsProcessorFeaturePresent(PF_AVX2_INSTRUCTIONS_AVAILABLE).as_bool() };
    let ram_total = memory_status().map_or(0, |m| m.ullTotalPhys);
    CpuInfo {
        name: read_cpu_name(),
        logical,
        avx2,
        ram_total,
    }
}

fn memory_status() -> Option<MEMORYSTATUSEX> {
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `dwLength` matches the size of `MEMORYSTATUSEX`.
    unsafe { GlobalMemoryStatusEx(&mut status) }
        .ok()
        .map(|()| status)
}

fn read_cpu_name() -> String {
    let mut buf = [0u16; 256];
    let mut size = std::mem::size_of_val(&buf) as u32;
    // SAFETY: reading a string value from HKLM into a stack buffer whose byte size is passed along.
    let err = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0"),
            w!("ProcessorNameString"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if err != ERROR_SUCCESS {
        return String::new();
    }
    let units = (size as usize / 2).min(buf.len());
    let text = String::from_utf16_lossy(&buf[..units]);
    text.trim_end_matches('\0').trim().to_string()
}

/// The MIT licence of llama.cpp (its release archives do not include it).
const LLAMA_CPP_LICENCE: &str = include_str!("llama-cpp-LICENSE.txt");

/// Writes `LICENSE` in `dir` unless the folder already has a file of that name.
fn ensure_licence(dir: &Path, text: &str) {
    let file = dir.join("LICENSE");
    if !file.exists()
        && let Err(e) = std::fs::write(&file, text)
    {
        log::warn!("speech: cannot write {}: {e}", file.display());
    }
}

/// The `tar.exe` that ships with Windows 10 (1809) and later, without a console window.
fn tar() -> Command {
    let system = std::env::var_os("SystemRoot").map_or_else(|| "C:/Windows".into(), PathBuf::from);
    let mut tar = Command::new(system.join("System32").join("tar.exe"));
    tar.creation_flags(CREATE_NO_WINDOW.0);
    tar
}

/// Unpacks `archive` into the empty folder `staging`.
pub fn unpack(archive: &Path, staging: &Path) -> Result<(), String> {
    run_tar(tar(), archive, staging)
}

/// What an engine just unpacked into `target` still needs: llama.cpp's licence.
pub fn unpacked(component: &Component, target: &Path) {
    if component.kind == ComponentKind::TranslationEngine {
        ensure_licence(target, LLAMA_CPP_LICENCE);
    }
}

#[cfg(test)]
mod tests;
