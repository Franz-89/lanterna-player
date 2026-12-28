//! What the speech runs take from this system when no window is there: the engines and the
//! downloads of core, and events sent into a channel the command reads.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Mutex, OnceLock};

use lanterna_core::common::download::FetchError;
use lanterna_core::common::messages::{Word, format_one_decimal};
use lanterna_core::speech::catalog::{self, Component};
use lanterna_core::speech::hardware::Reading;
use lanterna_core::speech::host;
use lanterna_core::speech::model_policy::TranslationPolicy;
use lanterna_core::speech::platform::{Platform, Sentence};
use lanterna_core::speech::process::{ServerLaunch, TiedChild};
use lanterna_core::speech::run::SpeechEvent;
use lanterna_core::speech::texts;

use crate::words;

/// The text of a word of core, as its sentences ask for it.
fn lookup(word: Word) -> &'static str {
    static TEXTS: OnceLock<Vec<String>> = OnceLock::new();
    &TEXTS.get_or_init(|| {
        Word::ALL
            .iter()
            .map(|word| words::text(word.id()))
            .collect()
    })[word as usize]
}

pub struct CliPlatform {
    events: Sender<SpeechEvent>,
    ffmpeg: Option<PathBuf>,
    /// The bytes of the download last asked about, for the progress in megabytes.
    download: AtomicU64,
    /// The parts of that download, by their ids.
    parts: Mutex<Vec<&'static str>>,
}

impl CliPlatform {
    pub fn new(events: Sender<SpeechEvent>, ffmpeg: Option<PathBuf>) -> CliPlatform {
        CliPlatform {
            events,
            ffmpeg,
            download: AtomicU64::new(0),
            parts: Mutex::default(),
        }
    }

    pub fn download_bytes(&self) -> u64 {
        self.download.load(Ordering::SeqCst)
    }

    /// The ids of what was last asked about.
    pub fn parts(&self) -> Vec<&'static str> {
        self.parts.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn asked(&self, components: &[&'static Component]) {
        *self.parts.lock().unwrap_or_else(|e| e.into_inner()) =
            components.iter().map(|c| c.id).collect();
        self.download
            .store(catalog::total_bytes(components), Ordering::SeqCst);
    }
}

impl Platform for CliPlatform {
    type Server = TiedChild<host::Tie>;

    const TRANSLATION_POLICY: TranslationPolicy = host::TRANSLATION_POLICY;

    fn send(&self, event: SpeechEvent) {
        // The command may have stopped listening.
        let _ = self.events.send(event);
    }

    fn text(&self, sentence: Sentence) -> String {
        match sentence {
            Sentence::ConfirmRecognition {
                question,
                components,
                folder,
            } => {
                self.asked(components);
                texts::confirm_recognition(&lookup, question, components, folder)
            }
            Sentence::ConfirmTranslation {
                question,
                components,
                folder,
            } => {
                self.asked(components);
                texts::confirm_download_keeping_old(&lookup, question, components, folder)
            }
            Sentence::NoTranslationEngine => {
                texts::unavailable(&lookup, "there is no translation engine for this computer")
            }
            Sentence::CannotTranslate { why, .. } => texts::unavailable_reason(&lookup, why),
            // No question: the command line keeps the model.
            Sentence::TooSlow { secs, limit, .. } => format!(
                "Translation on the processor took {} s for 10 lines (limit {} s): it is too slow \
                 for this computer.",
                format_one_decimal(&lookup, secs),
                limit.round()
            ),
        }
    }

    fn start_server(&self, launch: &ServerLaunch) -> io::Result<Self::Server> {
        host::start_server(launch)
    }

    fn start_tool(&self, command: &mut Command) -> io::Result<Child> {
        host::start_tool(command)
    }

    /// Windows has no engine named by the environment: the tests of a debug build take one so.
    #[cfg(all(windows, debug_assertions))]
    fn engine(
        &self,
        kind: lanterna_core::speech::runtime::RuntimeKind,
        models: &Path,
    ) -> lanterna_core::speech::runtime::Resolution {
        use lanterna_core::speech::runtime::{Engine, Resolution, RuntimeKind};
        let name = match kind {
            RuntimeKind::Whisper => "LANTERNA_WHISPER_SERVER",
            RuntimeKind::Llama => "LANTERNA_LLAMA_SERVER",
        };
        match std::env::var_os(name) {
            Some(exe) => Resolution::Found(Engine {
                exe: exe.into(),
                gpu: true,
            }),
            None => lanterna_core::speech::runtime::resolve_runtime_here(models, kind),
        }
    }

    fn hardware(&self) -> Reading {
        host::hardware()
    }

    fn ffmpeg(&self) -> Option<PathBuf> {
        self.ffmpeg.clone()
    }

    fn available_ram(&self) -> u64 {
        host::available_ram()
    }

    fn fetch(
        &self,
        component: &Component,
        dest: &Path,
        progress: &mut dyn FnMut(u64) -> bool,
    ) -> Result<(), FetchError> {
        #[cfg(not(windows))]
        use lanterna_core::common::download::fetch_verified;
        #[cfg(windows)]
        use lanterna_kit::platform::download::fetch_verified;
        fetch_verified(
            component.url,
            env!("CARGO_PKG_VERSION"),
            dest,
            component.size,
            component.sha256,
            progress,
        )
    }

    fn unpacked(&self, component: &Component, target: &Path) {
        host::unpacked(component, target);
    }

    fn removes_old_models(&self) -> bool {
        false
    }
}
