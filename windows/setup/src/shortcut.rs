//! Start menu and desktop shortcuts (COM).

use super::paths::LINK;
use crate::fs_ops::{Scratch, missing_ok};
use crate::win::save_shortcut;
use std::path::{Path, PathBuf};
use std::{fs, io};

/// Name prefix of the staging folder next to a shortcut. A setup killed half way leaves one behind.
const STAGE_PREFIX: &str = ".Lanterna.link-";

/// Removes the staging folders an earlier, interrupted setup left in `dir`. Only call it while
/// holding the operation lock, so no live setup is using one. Best effort.
pub(crate) fn clean_stale_stages(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let stale = entry
            .file_name()
            .to_string_lossy()
            .starts_with(STAGE_PREFIX)
            && fs::symlink_metadata(&path)
                .is_ok_and(|meta| meta.is_dir() && !crate::fs_ops::is_reparse_point(&meta));
        if stale && let Err(error) = crate::fs_ops::remove_dir(&path) {
            log::warn!("Could not remove {}: {error}", path.display());
        }
    }
}

pub(crate) struct Shortcut {
    path: PathBuf,
    stage: Option<Scratch>,
    previous: Option<Vec<u8>>,
    create: bool,
}

impl Shortcut {
    pub(crate) fn prepare(path: PathBuf, install_dir: &Path, create: bool) -> io::Result<Self> {
        let previous = match fs::read(&path) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        let stage = if create || previous.is_some() {
            let stage = Scratch::new(path.parent().unwrap(), STAGE_PREFIX)?;
            if create {
                save_shortcut(&stage.path().join(LINK), install_dir)?;
            }
            if let Some(previous) = &previous {
                fs::write(stage.path().join("previous.lnk"), previous)?;
            }
            Some(stage)
        } else {
            None
        };
        Ok(Self {
            path,
            stage,
            previous,
            create,
        })
    }

    pub(crate) fn apply(&self) -> io::Result<()> {
        if self.create {
            fs::rename(self.stage.as_ref().unwrap().path().join(LINK), &self.path)
        } else if self.previous.is_some() {
            missing_ok(fs::remove_file(&self.path))
        } else {
            Ok(())
        }
    }

    pub(crate) fn restore(&self) -> bool {
        let result = if self.previous.is_some() {
            fs::rename(
                self.stage.as_ref().unwrap().path().join("previous.lnk"),
                &self.path,
            )
        } else if self.create {
            missing_ok(fs::remove_file(&self.path))
        } else {
            Ok(())
        };
        if let Err(error) = result {
            log::error!("Could not restore {}: {error}", self.path.display());
            return false;
        }
        true
    }
}
