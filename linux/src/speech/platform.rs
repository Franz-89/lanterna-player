//! What the speech worker threads of the core get from Linux: servers the kernel ends with Lanterna,
//! the hardware, the interface texts and the `ureq` downloads.

use std::io;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command};
use std::sync::Arc;

use lanterna_core::common::download::{FetchError, fetch_verified};
use lanterna_core::speech::catalog::{self, Component, ComponentKind};
use lanterna_core::speech::model_policy::{Hardware, TranslationPolicy};
use lanterna_core::speech::platform::{Platform, Sentence};
use lanterna_core::speech::process::{ServerLaunch, TiedChild};
use lanterna_core::speech::run::{self, SpeechEvent};
use lanterna_core::speech::{translate_worker, worker};

use super::{Events, gpu, models, translate};
use crate::i18n::{self, Key};

/// This application, as the worker threads see it.
pub struct LinuxPlatform {
    events: Arc<Events>,
}

impl LinuxPlatform {
    pub fn new(events: Arc<Events>) -> Arc<LinuxPlatform> {
        Arc::new(LinuxPlatform { events })
    }
}

pub type Handle = run::Handle<TiedChild>;
pub type GenerationConfig = worker::Config<LinuxPlatform>;
pub type TranslationConfig = translate_worker::Config<LinuxPlatform>;

/// Makes the kernel kill the child when its parent goes away, so a crash of Lanterna cannot leave a
/// server or an ffmpeg behind.
///
/// `PR_SET_PDEATHSIG` fires when the *thread* that spawned the child exits, not the process: the
/// worker thread that starts a child must outlive it, or end it first (the worker kills its server
/// when it finishes). If the parent died between the fork and the `prctl` the child ends at once.
fn die_with_parent(cmd: &mut Command) {
    // SAFETY: the closure runs between fork and exec and calls only async-signal-safe functions.
    let parent = unsafe { libc::getpid() };
    unsafe {
        cmd.pre_exec(move || {
            if libc::prctl(
                libc::PR_SET_PDEATHSIG,
                libc::SIGKILL as libc::c_ulong,
                0,
                0,
                0,
            ) != 0
            {
                return Err(io::Error::last_os_error());
            }
            if libc::getppid() != parent {
                libc::_exit(1);
            }
            Ok(())
        });
    }
}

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
            i18n::text_with(
                Key::SpeechDownloadItem,
                &[
                    ("name", i18n::text(name)),
                    ("size", &catalog::megabytes(c.size).to_string()),
                ],
            )
        })
        .collect();
    let total = catalog::megabytes(catalog::total_bytes(components)).to_string();
    i18n::text_with(
        Key::SpeechConfirmDownload,
        &[
            ("items", &items.join("\n")),
            ("total", &total),
            ("folder", &folder.to_string_lossy()),
        ],
    )
}

impl Platform for LinuxPlatform {
    type Server = TiedChild;
    const TRANSLATION_POLICY: TranslationPolicy = models::POLICY;

    fn send(&self, event: SpeechEvent) {
        self.events.push(event);
    }

    fn text(&self, sentence: Sentence) -> String {
        match sentence {
            Sentence::ConfirmRecognition { components, folder } => confirm_text(components, folder),
            Sentence::ConfirmTranslation { components, folder } => {
                translate::confirm_text(components, folder)
            }
            Sentence::NoTranslationEngine => {
                i18n::text(Key::TranslationLocalUnavailable).to_string()
            }
            Sentence::CannotTranslate { why, .. } => translate::unavailable_reason_text(why),
            Sentence::TooSlow {
                secs,
                limit,
                model_bytes,
            } => translate::calibration_slow_text(secs, limit, model_bytes),
        }
    }

    fn start_server(&self, launch: &ServerLaunch) -> io::Result<TiedChild> {
        let mut command = launch.command();
        die_with_parent(&mut command);
        Ok(TiedChild::new(command.spawn()?, ()))
    }

    fn start_tool(&self, command: &mut Command) -> io::Result<Child> {
        die_with_parent(command);
        command.spawn()
    }

    fn hardware(&self) -> Arc<Hardware> {
        gpu::hardware()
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
}

#[cfg(test)]
mod tests;
