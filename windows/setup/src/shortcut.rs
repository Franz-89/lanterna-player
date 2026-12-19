//! Start menu and desktop shortcuts (COM).

use super::paths::LINK;
use crate::fs_ops::{Scratch, missing_ok};
use crate::win::save_shortcut;
use std::path::{Path, PathBuf};
use std::{fs, io};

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
            let stage = Scratch::new(path.parent().unwrap(), ".Lanterna.link-")?;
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
