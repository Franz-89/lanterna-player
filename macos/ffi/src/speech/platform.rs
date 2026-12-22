//! What the speech worker threads of the core get from the Mac: servers watched by a small shell so
//! that they end with Lanterna, the facts of the chip, the interface texts and the `ureq` downloads.

use std::io;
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

use super::models::{self, Capacity, Why};
use super::{Events, gpu, procs, translate};
use crate::strings::{self, Key};

/// This application, as the worker threads see it.
pub struct MacPlatform {
    events: Arc<Events>,
}

impl MacPlatform {
    pub fn new(events: Arc<Events>) -> Arc<MacPlatform> {
        Arc::new(MacPlatform { events })
    }
}

pub type Handle = run::Handle<TiedChild>;
pub type GenerationConfig = worker::Config<MacPlatform>;
pub type TranslationConfig = translate_worker::Config<MacPlatform>;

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

/// The words of a run's sentence. The Mac has reasons of its own: no Apple chip, or too little memory
/// (the shared ones speak of graphics cards and processors).
fn text(sentence: Sentence) -> String {
    let unavailable = |capacity: &Capacity| {
        let light = lanterna_core::speech::TranslationModel::Light;
        models::availability(light, capacity).err()
    };
    match sentence {
        Sentence::ConfirmRecognition { components, folder } => confirm_text(components, folder),
        Sentence::ConfirmTranslation { components, folder } => {
            translate::confirm_text(components, folder)
        }
        // An Intel Mac has no engine at all, and that is the reason to give.
        Sentence::NoTranslationEngine => match unavailable(&models::capacity()) {
            Some(why) => translate::unavailable_reason_text(why),
            None => strings::text(Key::SpeechErrorUnavailable).to_string(),
        },
        Sentence::CannotTranslate { capacity, .. } => {
            let capacity = Capacity {
                gpu: capacity.gpu,
                vram: capacity.vram,
            };
            let why = unavailable(&capacity).unwrap_or(Why::NoAppleChip);
            translate::unavailable_reason_text(why)
        }
        // Never said: the translation of the Mac has no processor path to be too slow on.
        Sentence::TooSlow { .. } => String::new(),
    }
}

impl Platform for MacPlatform {
    type Server = TiedChild;
    const TRANSLATION_POLICY: TranslationPolicy = models::POLICY;

    fn send(&self, event: SpeechEvent) {
        self.events.push(event);
    }

    fn text(&self, sentence: Sentence) -> String {
        text(sentence)
    }

    /// The variables of the launch pick a Vulkan device: the engines here run on Metal, so the server
    /// gets the environment of the app as it is.
    fn start_server(&self, launch: &ServerLaunch) -> io::Result<TiedChild> {
        let launch = ServerLaunch {
            envs: &[],
            ..*launch
        };
        let child = launch.command().spawn()?;
        procs::die_with_parent(&child);
        Ok(TiedChild::new(child, ()))
    }

    // A chunk takes seconds and ends when its pipe closes: no watchdog is needed.
    fn start_tool(&self, command: &mut Command) -> io::Result<Child> {
        command.spawn()
    }

    fn hardware(&self) -> Arc<Hardware> {
        gpu::hardware()
    }

    /// Only the processor path of the translation asks, and the Mac has none.
    fn available_ram(&self) -> u64 {
        0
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
