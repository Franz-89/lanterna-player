//! Removing the model files of an earlier layout and of a model the user dropped, once the server is stopped.

use super::*;

/// Held while a model file is verified and the old one is removed on its account, and while a model
/// is deleted: runs of different sessions never see one of them half done.
pub(super) static MODEL_FILES: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Removes the old translation files only after `model` has been verified by SHA-256 (just
/// downloaded and still there, or checked on disk here) and the run was not cancelled meanwhile.
/// Never trusts the size alone.
pub(super) fn cleanup_legacy_if_verified(
    root: &Path,
    model: &Component,
    just_downloaded: bool,
    stop: &AtomicBool,
) -> u64 {
    if logic::legacy_translation_files(root).is_empty() {
        return 0;
    }
    let _files = MODEL_FILES.lock().unwrap_or_else(|e| e.into_inner());
    let verified = if just_downloaded {
        model.main_file(root).is_file()
    } else {
        install::verify_component(root, model)
    };
    // Hashing takes long: a cancellation that came meanwhile leaves the old model where it is.
    logic::cleanup_legacy(root, verified && !stop.load(Ordering::SeqCst))
}

/// Stops the running `llama-server` and waits for it to exit before removing `model_path`, leaving
/// the engine untouched. True when the file is gone. A run cancelled meanwhile deletes nothing.
pub(super) fn delete_model_after_stopping_server(
    slot: &ServerSlot,
    stop: &AtomicBool,
    backend: &mut Backend,
    model_path: &Path,
) -> bool {
    slot.stop_and_wait();
    backend.forget_server();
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
