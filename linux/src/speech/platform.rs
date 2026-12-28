//! What the speech worker threads of the core get from the Linux app: the interface texts and the
//! `ureq` downloads; processes and hardware are `lanterna_core::speech::host`.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::Arc;

use lanterna_core::common::download::{FetchError, fetch_verified};
use lanterna_core::speech::catalog::Component;
use lanterna_core::speech::hardware::Reading;
use lanterna_core::speech::host;
use lanterna_core::speech::model_policy::TranslationPolicy;
use lanterna_core::speech::platform::{Platform, Sentence};
use lanterna_core::speech::process::{ServerLaunch, TiedChild};
use lanterna_core::speech::run::SpeechEvent;
use lanterna_core::speech::texts;

use super::{Events, translate};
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

impl Platform for LinuxPlatform {
    type Server = TiedChild;
    const TRANSLATION_POLICY: TranslationPolicy = host::TRANSLATION_POLICY;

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
        host::start_server(launch)
    }

    fn start_tool(&self, command: &mut Command) -> io::Result<Child> {
        host::start_tool(command)
    }

    fn hardware(&self) -> Reading {
        host::hardware()
    }

    fn ffmpeg(&self) -> Option<PathBuf> {
        crate::cast::find_ffmpeg()
    }

    fn available_ram(&self) -> u64 {
        host::available_ram()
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
