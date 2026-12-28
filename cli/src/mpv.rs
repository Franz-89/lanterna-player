//! The libmpv of the program, loaded once and for good.

use std::path::Path;
use std::sync::Arc;

use lanterna_core::Result;
use lanterna_core::engine::mpv::MpvLib;

/// Loads libmpv and never unloads it: threads of libmpv and of its libraries can outlive the last
/// instance, and unmapping their code under them crashes the command as it ends.
pub(crate) fn load(path: &Path) -> Result<Arc<MpvLib>> {
    let lib = MpvLib::load(path)?;
    std::mem::forget(Arc::clone(&lib));
    Ok(lib)
}
