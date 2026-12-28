//! What the speech worker threads of the core get from the Windows app: questions shown by the thread
//! that asks, the interface texts and WinHTTP downloads; processes, hardware and unpacking are
//! `lanterna_core::speech::host`.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use lanterna_core::common::download::FetchError;
use lanterna_core::speech::catalog::Component;
use lanterna_core::speech::hardware::Reading;
use lanterna_core::speech::host;
use lanterna_core::speech::model_policy::TranslationPolicy;
use lanterna_core::speech::platform::{Ask, Platform, Sentence};
use lanterna_core::speech::process::{ServerLaunch, TiedChild};
use lanterna_core::speech::run::{AskKind, SpeechEvent};
use lanterna_core::speech::texts;
use windows::Win32::Foundation::HWND;

use super::translate;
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

impl Platform for WindowsPlatform {
    type Server = TiedChild<host::Tie>;
    const TRANSLATION_POLICY: TranslationPolicy = host::TRANSLATION_POLICY;

    fn send(&self, event: SpeechEvent) {
        self.events.push(CoreEvent::Speech(event));
    }

    fn text(&self, sentence: Sentence) -> String {
        match sentence {
            Sentence::ConfirmRecognition {
                question,
                components,
                folder,
            } => texts::confirm_recognition(&strings::word, question, components, folder),
            Sentence::ConfirmTranslation {
                question,
                components,
                folder,
            } => translate::confirm_text(question, components, folder),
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

    fn start_server(&self, launch: &ServerLaunch) -> io::Result<TiedChild<host::Tie>> {
        host::start_server(launch)
    }

    fn start_tool(&self, command: &mut Command) -> io::Result<Child> {
        host::start_tool(command)
    }

    fn hardware(&self) -> Reading {
        host::hardware()
    }

    fn ffmpeg(&self) -> Option<PathBuf> {
        super::procs::bundled_ffmpeg()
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

    fn unpacked(&self, component: &Component, target: &Path) {
        host::unpacked(component, target);
    }
}

#[cfg(test)]
mod tests;
