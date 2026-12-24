//! Refreshes the interface and serializes language updates to the installed shell integration.

use std::sync::mpsc::{Sender, channel};
use std::thread::{self, JoinHandle};

use crate::app::App;
use crate::platform::associations::update_associations;
use crate::platform::util::interface_language;
use crate::strings::{self, Lang};

#[derive(Default)]
pub(crate) struct LanguageUpdates {
    worker: Option<(Sender<Lang>, JoinHandle<()>)>,
}

impl LanguageUpdates {
    /// Queues the shell file-type names for `lang`; they are written in order on a background thread.
    fn send(&mut self, lang: Lang) {
        if self.worker.is_none() {
            let (tx, rx) = channel::<Lang>();
            let thread = thread::Builder::new()
                .name("lanterna-language".into())
                .spawn(move || {
                    for lang in rx {
                        update_associations(lang);
                    }
                });
            match thread {
                Ok(thread) => self.worker = Some((tx, thread)),
                Err(e) => {
                    log::warn!("cannot start shell language update thread: {e}");
                    return;
                }
            }
        }
        if !self
            .worker
            .as_ref()
            .is_some_and(|(tx, _)| tx.send(lang).is_ok())
        {
            log::warn!("shell language update thread stopped");
            self.worker = None;
        }
    }
}

impl Drop for LanguageUpdates {
    fn drop(&mut self) {
        // The window and its message loop have closed. Finish any registry writes before exit.
        if let Some((tx, thread)) = self.worker.take() {
            drop(tx);
            if thread.join().is_err() {
                log::warn!("shell language update thread failed");
            }
        }
    }
}

impl App {
    pub(crate) fn change_ui_language(&mut self) {
        // Automatic: the installer's registry value, then Windows. The app never writes that value, so this is a
        // cheap read that can happen right here.
        let lang = self
            .settings
            .ui_language
            .as_deref()
            .and_then(strings::match_language)
            .unwrap_or_else(|| interface_language(None).0);
        if !self.opts.measure {
            self.language_updates.send(lang);
        }
        self.apply_ui_language(lang);
    }

    fn apply_ui_language(&mut self, lang: Lang) {
        if strings::language() == lang {
            return;
        }
        // The snapshot is taken before the switch: the names already read the new language after it.
        let names = crate::a11y::uia::clients_are_listening().then(|| self.uia_names());
        strings::set_language(lang);
        log::info!("interface language changed to {}", lang.code());
        // The renames are raised below from the snapshot; the bar sync must not raise them twice.
        self.uia_forget_bar_events();
        let rows = self.settings_rows();
        self.with_ui(move |ui| ui.refresh_language(rows));
        // The language translations go into may follow the interface, and its name is worded.
        self.transcript_surroundings();
        self.transcript_refresh();
        self.dirty_settings = true;
        self.dirty_empty = true;
        self.dirty_bar = true;
        self.sync_bar();
        self.refresh_gear();
        self.sync_audio_labels();
        self.refresh_osd();
        self.update_tooltip();
        self.set_window_title();
        self.sync_integrations();
        self.flush();
        if let Some(names) = names {
            self.uia_announce_renames(&names);
        }
    }
}
