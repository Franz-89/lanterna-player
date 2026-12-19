//! Where the licence texts and the third-party notices of the bundled libraries are found at run time.

use crate::panels::about;
use crate::panels::about::Component;
use std::path::{Path, PathBuf};

/// Name of the third-party notices file installed next to the licences folder.
pub const NOTICES_FILE: &str = "THIRD-PARTY-NOTICES.txt";

/// Where the licence texts of the bundled libraries were found.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Licences {
    pub components: Vec<Component>,
    /// The `licenses` folder.
    pub folder: Option<PathBuf>,
    pub notices: Option<PathBuf>,
}

/// Looks for `licenses/README.txt` and the notices file in each of `bases`; the first one that has
/// any of them wins. Nothing is found in a build that ships none (a distribution package installs
/// them under `/usr/share/lanterna`), and the panel then says so and offers no buttons.
pub(crate) fn discover_licences(bases: &[PathBuf]) -> Licences {
    for base in bases {
        let folder = base.join("licenses");
        let found = Licences {
            components: std::fs::read(folder.join("README.txt"))
                .map(|b| about::parse_components(&String::from_utf8_lossy(&b)))
                .unwrap_or_default(),
            folder: folder.is_dir().then_some(folder),
            notices: Some(base.join(NOTICES_FILE)).filter(|f| f.is_file()),
        };
        if found != Licences::default() {
            return found;
        }
    }
    Licences::default()
}

/// Folders searched for the licences: next to the executable (a portable build), then the
/// installed data folders.
pub(crate) fn licence_bases() -> Vec<PathBuf> {
    let mut bases = Vec::new();
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
    {
        bases.push(dir.join("../share/lanterna"));
        bases.push(dir);
    }
    bases.push(PathBuf::from("/usr/local/share/lanterna"));
    bases.push(PathBuf::from("/usr/share/lanterna"));
    bases
}

#[cfg(test)]
mod tests;
