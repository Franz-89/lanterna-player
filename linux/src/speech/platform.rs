//! What the speech worker threads of the core get from Linux: servers the kernel ends with Lanterna,
//! the hardware, the interface texts and the `ureq` downloads.

use std::io;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::Arc;

use lanterna_core::common::download::{FetchError, fetch_verified};
use lanterna_core::speech::catalog::Component;
use lanterna_core::speech::hardware::Reading;
use lanterna_core::speech::model_policy::TranslationPolicy;
use lanterna_core::speech::platform::{Platform, Sentence};
use lanterna_core::speech::process::{ServerLaunch, TiedChild};
use lanterna_core::speech::run::SpeechEvent;
use lanterna_core::speech::texts;

use super::{Events, gpu, translate};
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

#[cfg(test)]
pub type Handle = lanterna_core::speech::run::Handle<TiedChild>;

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

impl Platform for LinuxPlatform {
    type Server = TiedChild;
    /// The translation runs on the processor when the graphics card cannot hold the light model.
    const TRANSLATION_POLICY: TranslationPolicy = TranslationPolicy::CpuFallback;

    fn send(&self, event: SpeechEvent) {
        self.events.push(event);
    }

    fn text(&self, sentence: Sentence) -> String {
        match sentence {
            Sentence::ConfirmRecognition {
                question,
                components,
                folder,
            } => texts::confirm_recognition(&i18n::word, question, components, folder),
            Sentence::ConfirmTranslation {
                question,
                components,
                folder,
            } => translate::confirm_text(question, components, folder),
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

    fn hardware(&self) -> Reading {
        gpu::read()
    }

    fn ffmpeg(&self) -> Option<PathBuf> {
        crate::cast::find_ffmpeg()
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
