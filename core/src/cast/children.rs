//! A hook for the `ffmpeg` children of casting. An app that must tie them to its own lifetime (the
//! Windows app puts them in a job object that kills them when Lanterna ends, so a crash or a
//! hard kill leaves no `ffmpeg.exe` running from the install folder) registers it once.

use std::process::Child;
use std::sync::Mutex;

type Hook = fn(&Child);

static HOOK: Mutex<Option<Hook>> = Mutex::new(None);

/// Registers the function called with every `ffmpeg` child right after it was spawned (replaces
/// an earlier one).
pub fn set_child_hook(hook: fn(&Child)) {
    *HOOK.lock().unwrap_or_else(|e| e.into_inner()) = Some(hook);
}

/// Hands a freshly spawned child to the hook, if one is set.
pub(crate) fn adopt(child: &Child) {
    let hook = *HOOK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(hook) = hook {
        hook(child);
    }
}

#[cfg(test)]
mod tests;
