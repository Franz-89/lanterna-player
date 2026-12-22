//! What the speech worker threads of the core get from Windows: servers in a job object, questions
//! shown by the thread that asks, the hardware, the interface texts, WinHTTP downloads, the system's
//! `tar.exe` and the licence the llama.cpp archive lacks.

use std::io;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use lanterna_core::common::download::FetchError;
use lanterna_core::speech::catalog::{self, Component, ComponentKind};
use lanterna_core::speech::model_policy::{Hardware, TranslationPolicy};
use lanterna_core::speech::platform::{Ask, Platform, Sentence, run_tar};
use lanterna_core::speech::process::{ServerLaunch, TiedChild};
use lanterna_core::speech::run::{self, AskKind, SpeechEvent};
use lanterna_core::speech::{translate_worker, worker};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

use super::procs::{Job, start_in_job};
use super::{gpu, models, translate};
use crate::dialogs::{self, Buttons};
use crate::strings::{self, Key};
use crate::updates::download::fetch_verified;
use crate::video::engine::{CoreEvent, Events};

/// This application, as the worker threads see it.
pub struct WindowsPlatform {
    events: Arc<Events>,
    /// The main window, the owner of the questions (an `HWND` as an integer, so that a thread can
    /// have it).
    owner: isize,
}

impl WindowsPlatform {
    pub fn new(events: Arc<Events>, owner: HWND) -> Arc<WindowsPlatform> {
        Arc::new(WindowsPlatform {
            events,
            owner: owner.0 as isize,
        })
    }
}

pub type Handle = run::Handle<TiedChild<Job>>;
pub type GenerationConfig = worker::Config<WindowsPlatform>;
pub type TranslationConfig = translate_worker::Config<WindowsPlatform>;

/// What the question before the download of the recognition says: the parts, the total and the folder.
fn confirm_text(components: &[&Component], folder: &Path) -> String {
    let items: Vec<String> = components
        .iter()
        .map(|c| {
            let name = match (c.kind, c.id == catalog::WHISPER_TURBO.id) {
                (ComponentKind::Engine, _) => Key::SpeechComponentEngine,
                (_, true) => Key::SpeechComponentModelAccurate,
                _ => Key::SpeechComponentModelFast,
            };
            strings::text_with(
                Key::SpeechDownloadItem,
                &[
                    ("name", strings::text(name)),
                    ("size", &catalog::megabytes(c.size).to_string()),
                ],
            )
        })
        .collect();
    let total = catalog::megabytes(catalog::total_bytes(components)).to_string();
    strings::text_with(
        Key::SpeechConfirmDownload,
        &[
            ("items", &items.join("\n")),
            ("total", &total),
            ("folder", &folder.to_string_lossy()),
        ],
    )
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

/// The bytes a normal user can still write on the volume that holds `root` (or its nearest existing
/// parent); `None` when Windows does not say, which refuses nothing.
fn free_space(root: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::core::PCWSTR;

    let existing = root.ancestors().find(|p| p.exists())?;
    let wide: Vec<u16> = existing.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0u64;
    // SAFETY: `wide` is a NUL-terminated path that outlives the call; `free` is a valid out pointer
    // and the other two out parameters are optional.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), Some(&raw mut free), None, None) }
        .ok()
        .map(|()| free)
}

/// The `tar.exe` that ships with Windows 10 (1809) and later, without a console window.
fn tar() -> Command {
    let system = std::env::var_os("SystemRoot")
        .map_or_else(|| "C:/Windows".into(), std::path::PathBuf::from);
    let mut tar = Command::new(system.join("System32").join("tar.exe"));
    tar.creation_flags(CREATE_NO_WINDOW.0);
    tar
}

impl Platform for WindowsPlatform {
    type Server = TiedChild<Job>;
    const TRANSLATION_POLICY: TranslationPolicy = models::POLICY;

    fn send(&self, event: SpeechEvent) {
        self.events.push(CoreEvent::Speech(event));
    }

    fn text(&self, sentence: Sentence) -> String {
        match sentence {
            Sentence::ConfirmRecognition { components, folder } => confirm_text(components, folder),
            Sentence::ConfirmTranslation { components, folder } => {
                translate::confirm_text(components, folder)
            }
            // Every PC has an engine to download; this is for a release that has not published it.
            Sentence::NoTranslationEngine => strings::text(Key::SpeechErrorUnavailable).to_string(),
            Sentence::CannotTranslate { why, .. } => translate::unavailable_reason_text(why),
            Sentence::TooSlow {
                secs,
                limit,
                model_bytes,
            } => translate::calibration_slow_text(secs, limit, model_bytes),
        }
    }

    /// The dialog runs its own message loop on the thread of the run, over the main window.
    fn ask(&self, ask: Ask, stop: &Arc<AtomicBool>) -> bool {
        let buttons = match ask.kind {
            AskKind::Download => Buttons::Download,
            AskKind::Ok => Buttons::OkCancel,
            AskKind::DeleteKeep => Buttons::DeleteKeep,
        };
        dialogs::ask_unless_stopped(HWND(self.owner as *mut _), &ask.text, buttons, stop)
    }

    fn start_server(&self, launch: &ServerLaunch) -> io::Result<TiedChild<Job>> {
        start_in_job(launch.command())
    }

    fn start_tool(&self, command: &mut Command) -> io::Result<Child> {
        command.creation_flags(CREATE_NO_WINDOW.0).spawn()
    }

    fn hardware(&self) -> Arc<Hardware> {
        gpu::read().hardware
    }

    fn available_ram(&self) -> u64 {
        gpu::available_ram()
    }

    fn fetch(
        &self,
        c: &Component,
        dest: &Path,
        progress: &mut dyn FnMut(u64) -> bool,
    ) -> Result<(), FetchError> {
        let version = env!("CARGO_PKG_VERSION");
        fetch_verified(c.url, version, dest, c.size, c.sha256, progress)
    }

    fn free_space(&self, root: &Path) -> Option<u64> {
        free_space(root)
    }

    fn unpack(&self, archive: &Path, staging: &Path) -> Result<(), String> {
        run_tar(tar(), archive, staging)
    }

    fn unpacked(&self, component: &Component, target: &Path) {
        if component.kind == ComponentKind::TranslationEngine {
            ensure_licence(target, LLAMA_CPP_LICENCE);
        }
    }
}

#[cfg(test)]
mod tests;
