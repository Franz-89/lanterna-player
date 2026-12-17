//! Refreshes the interface and serializes language updates to the installed shell integration.

use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SAM_FLAGS, REG_SZ, RegCloseKey, RegOpenKeyExW, RegSetValueExW,
};
use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
use windows::core::PCWSTR;

use super::App;
use crate::engine::{CoreEvent, Events};
use crate::strings::{self, Key, Lang};
use crate::ui::settings_panel;
use crate::util::{interface_language, wide};

#[derive(Default)]
pub(super) struct LanguageUpdates {
    worker: Option<(Sender<Request>, JoinHandle<()>)>,
    latest: u64,
}

struct Request {
    id: u64,
    explicit: Option<Lang>,
}

impl LanguageUpdates {
    fn send(&mut self, explicit: Option<Lang>, events: &Arc<Events>) -> bool {
        self.latest += 1;
        if self.worker.is_none() {
            let (tx, rx) = channel::<Request>();
            let events = Arc::clone(events);
            let thread = thread::Builder::new().name("lanterna-language".into()).spawn(move || {
                for request in rx {
                    let effective = request.explicit.unwrap_or_else(|| {
                        // Automatic: the installer's registry value, then Windows. The app never writes that value.
                        let (lang, _) = interface_language(None);
                        events.push(CoreEvent::AutomaticLanguage(request.id, lang));
                        lang
                    });
                    update_associations(effective);
                }
            });
            match thread {
                Ok(thread) => self.worker = Some((tx, thread)),
                Err(e) => {
                    log::warn!("cannot start shell language update thread: {e}");
                    return false;
                }
            }
        }
        let sent = self.worker.as_ref().is_some_and(|(tx, _)| tx.send(Request { id: self.latest, explicit }).is_ok());
        if !sent {
            log::warn!("shell language update thread stopped");
            self.worker = None;
        }
        sent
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
    pub(super) fn change_ui_language(&mut self) {
        let explicit = self.settings.ui_language.as_deref().and_then(strings::match_language);
        let queued = !self.opts.measure && self.language_updates.send(explicit, &self.events);
        if let Some(lang) = explicit {
            self.apply_ui_language(lang);
        } else if !queued {
            self.apply_ui_language(interface_language(None).0);
        }
    }

    pub(super) fn on_automatic_language(&mut self, request: u64, lang: Lang) {
        if request == self.language_updates.latest && self.settings.ui_language.is_none() {
            self.apply_ui_language(lang);
        }
    }

    fn apply_ui_language(&mut self, lang: Lang) {
        if strings::language() == lang {
            return;
        }
        strings::set_language(lang);
        log::info!("interface language changed to {}", lang.code());

        let rows = settings_panel::rows_for(&self.settings, self.auto_update_enabled());
        self.with_ui(move |ui| ui.refresh_language(rows));
        self.dirty_settings = true;
        self.dirty_empty = true;
        self.dirty_bar = true;
        self.sync_bar();
        self.sync_audio_labels();
        self.refresh_osd();
        self.update_tooltip();
        self.set_window_title();
        self.sync_integrations();
        self.flush();
    }
}

const VIDEO_CLASS: &str = "Software\\Classes\\Lanterna.VideoFile";
const AUDIO_CLASS: &str = "Software\\Classes\\Lanterna.AudioFile";
const CAPABILITIES_KEY: &str = "Software\\Lanterna\\Capabilities";

struct RegistryKey(HKEY);

impl RegistryKey {
    fn open(path: &str, access: REG_SAM_FLAGS) -> Result<Self, WIN32_ERROR> {
        let path = wide(path);
        let mut key = HKEY::default();
        // SAFETY: path is NUL-terminated and key receives a handle to an existing subkey.
        let status = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(path.as_ptr()), None, access, &mut key) };
        if status == ERROR_SUCCESS { Ok(Self(key)) } else { Err(status) }
    }

    fn set(&self, path: &str, name: &str, value: &str) {
        let name_wide = wide(name);
        let data: Vec<u8> = value.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        // SAFETY: the handle is valid, and the name and value are NUL-terminated UTF-16.
        let status = unsafe { RegSetValueExW(self.0, PCWSTR(name_wide.as_ptr()), None, REG_SZ, Some(&data)) };
        if status != ERROR_SUCCESS {
            log::warn!("cannot write HKCU\\{path} value {name:?}: {status:?}");
        }
    }
}

impl Drop for RegistryKey {
    fn drop(&mut self) {
        // SAFETY: this is an owned handle from RegOpenKeyExW.
        unsafe { let _ = RegCloseKey(self.0); }
    }
}

/// Registry values rewritten for the effective language. `HKCU\\Software\\Lanterna\\Language` is not among them:
/// it belongs to the installer, so Automatic always falls back to the installer's choice, then Windows.
fn association_values(lang: Lang) -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
    let video = strings::text_in(lang, Key::FileTypeVideo);
    let audio = strings::text_in(lang, Key::FileTypeAudio);
    let description = strings::text_in(lang, Key::AppDescription);
    vec![
        (VIDEO_CLASS, vec![("", video), ("FriendlyTypeName", video)]),
        (AUDIO_CLASS, vec![("", audio), ("FriendlyTypeName", audio)]),
        (CAPABILITIES_KEY, vec![("ApplicationDescription", description)]),
    ]
}

fn update_associations(lang: Lang) {
    match RegistryKey::open(VIDEO_CLASS, KEY_QUERY_VALUE) {
        Ok(_) => {}
        Err(ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) => return,
        Err(e) => {
            log::warn!("cannot check whether Lanterna is installed: {e:?}");
            return;
        }
    }

    for (path, values) in association_values(lang) {
        match RegistryKey::open(path, KEY_SET_VALUE) {
            Ok(key) => {
                for (name, value) in values {
                    key.set(path, name, value);
                }
            }
            Err(e) => log::warn!("cannot open HKCU\\{path} for language update: {e:?}"),
        }
    }
    // SAFETY: an association change is global and has no item pointers.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_writes_the_installer_language_value() {
        for &lang in Lang::ALL {
            for (path, values) in association_values(lang) {
                assert_ne!(path, "Software\\Lanterna", "the app key must stay untouched");
                assert!(values.iter().all(|(name, _)| *name != "Language"));
            }
        }
    }
}
