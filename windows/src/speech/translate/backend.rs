//! The translation model files and the server process that serves them.

use super::config::Config;
use super::session::Started;
use super::{TOutcome, install};
use crate::speech::logic::{self};
use crate::speech::models::Plan;
use crate::speech::procs::ServerSlot;
use lanterna_core::speech::catalog::Component;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// Held while a model file is verified and the legacy one is removed on its account, and while a model
/// is deleted: runs of different sessions never see one of them half done.
static MODEL_FILES: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Removes legacy translation files only after `model_component` has been verified by SHA-256
/// (either just downloaded via `fetch_verified`, and still there, or verified on disk here) and the run
/// was not cancelled meanwhile. Never trusts size alone.
pub(crate) fn cleanup_legacy_if_verified(
    root: &Path,
    model_component: &Component,
    just_downloaded: bool,
    stop: &AtomicBool,
) -> u64 {
    if logic::legacy_translation_files(root).is_empty() {
        return 0;
    }
    let _files = MODEL_FILES.lock().unwrap_or_else(|e| e.into_inner());
    let verified = if just_downloaded {
        model_component.main_file(root).is_file()
    } else {
        install::verify_component(root, model_component)
    };
    // Hashing takes long: a cancellation that came meanwhile leaves the old model where it is.
    logic::cleanup_legacy(root, verified && !stop.load(Ordering::SeqCst))
}

/// Stops the running `llama-server` and waits for it to exit before removing `model_path`,
/// leaving the engine binary untouched. Returns true when the file is gone. A run that is
/// cancelled meanwhile (its cancellation may have emptied the slot already) deletes nothing.
pub(crate) fn delete_model_after_stopping_server(
    slot: &ServerSlot,
    stop: &AtomicBool,
    backend: &mut Backend,
    model_path: &Path,
) -> bool {
    slot.stop_and_wait();
    backend.port = None;
    backend.key = None;
    let _files = MODEL_FILES.lock().unwrap_or_else(|e| e.into_inner());
    if stop.load(Ordering::SeqCst) {
        return false;
    }
    match std::fs::remove_file(model_path) {
        Ok(()) => {
            log::info!("translate: deleted slow model {}", model_path.display());
            true
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
        Err(e) => {
            log::warn!("translate: could not delete {}: {e}", model_path.display());
            false
        }
    }
}

/// Local `llama-server` on this PC, started when needed.
#[derive(Default)]
pub(crate) struct Backend {
    pub(crate) port: Option<u16>,
    /// The key the running server asks for; a new server has a new key.
    pub(crate) key: Option<String>,
    /// Tests can point directly at an already-running loopback server instead of spawning `llama-server`.
    #[cfg(test)]
    pub(crate) fixed_port: bool,
}

impl Backend {
    /// The server died: the next request starts it again.
    pub(crate) fn forget_if_exited(&mut self, slot: &ServerSlot) {
        #[cfg(test)]
        if self.fixed_port {
            return;
        }
        if slot.exited() {
            self.port = None;
            self.key = None;
        }
    }
}

pub(crate) fn ensure_server(
    cfg: &Config,
    plan: Plan,
    backend: &mut Backend,
    start_server: &mut impl FnMut(&Config, Plan) -> Result<Started, TOutcome>,
) -> Result<(u16, bool), TOutcome> {
    match backend.port {
        #[cfg(test)]
        Some(p) if backend.fixed_port => Ok((p, false)),
        Some(p) if !cfg.slot.exited() => Ok((p, false)),
        _ => {
            let (port, key) = start_server(cfg, plan)?;
            backend.port = Some(port);
            backend.key = key;
            Ok((port, true))
        }
    }
}
