//! Where the player lives: install, data and shortcut folders, and the sandbox for tests.

use super::pathutil::is_inside;
use super::pathutil::normalize;
use crate::registry::Registry;
use crate::win::known_folder;
use crate::win::random_id;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, io};
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_LocalAppData, FOLDERID_Programs, FOLDERID_RoamingAppData,
};

pub(crate) const LINK: &str = "Lanterna.lnk";

pub(crate) const PLAYER: &str = "lanterna.exe";

/// The folder of the command line, inside the install folder: what goes on the user's `PATH`.
/// The program in it has the player's name, so `lanterna` in a terminal is the command.
pub(crate) const COMMAND_DIR: &str = "bin";

/// The command line, as the payload and the manifest name it.
pub(crate) const COMMAND_FILE: &str = "bin/lanterna.exe";

/// How long a locked leftover is retried, and how often.
pub(crate) const CLEAN_PATIENCE: Duration = Duration::from_secs(2);

pub(crate) const CLEAN_RETRY: Duration = Duration::from_millis(100);

pub(crate) const UNINSTALLER: &str = "lanterna-uninstall.exe";

#[derive(Clone, Debug)]
pub struct Paths {
    pub install_dir: PathBuf,
    pub start_menu_dir: PathBuf,
    pub desktop_dir: PathBuf,
    pub roaming_data_dir: PathBuf,
    pub local_data_dir: PathBuf,
    pub settings_dir: PathBuf,
    pub temp_dir: PathBuf,
}

impl Paths {
    pub fn for_current_user() -> io::Result<Self> {
        let local = known_folder(&FOLDERID_LocalAppData)?;
        let roaming = known_folder(&FOLDERID_RoamingAppData)?;
        Ok(Self {
            install_dir: local.join(r"Programs\Lanterna"),
            start_menu_dir: known_folder(&FOLDERID_Programs)?,
            desktop_dir: known_folder(&FOLDERID_Desktop)?,
            roaming_data_dir: roaming.join("Lanterna"),
            local_data_dir: local.join("Lanterna"),
            settings_dir: lanterna_core::default_dirs().config_dir,
            temp_dir: std::env::temp_dir(),
        })
    }
}

/// File inside a test root that remembers its private registry sandbox ID between runs.
pub const TEST_REGISTRY_ID_FILE: &str = "registry-id.txt";

impl Paths {
    /// Every directory below one test root, so nothing of the real user profile is touched.
    pub fn sandbox(root: &Path) -> Self {
        let roaming = root.join("AppData").join("Lanterna");
        Self {
            install_dir: root.join("Programs").join("Lanterna"),
            start_menu_dir: root.join("StartMenu"),
            desktop_dir: root.join("Desktop"),
            settings_dir: roaming.clone(),
            roaming_data_dir: roaming,
            local_data_dir: root.join("LocalAppData").join("Lanterna"),
            temp_dir: root.join("Temp"),
        }
    }
}

/// The only place that chooses between production and test locations.
///
/// Production values are used only when no test root was requested. A test root switches the
/// install directory, Start menu, desktop, data directories, temporary files and the registry
/// (to `HKCU\Software\LanternaSetupTest\<id>`) at once.
pub struct Environment {
    pub paths: Paths,
    pub registry: Registry,
    pub test_root: Option<PathBuf>,
}

impl Environment {
    pub fn production() -> io::Result<Self> {
        Ok(Self {
            paths: Paths::for_current_user()?,
            registry: Registry::current_user(),
            test_root: None,
        })
    }

    pub fn test(root: &Path) -> io::Result<Self> {
        fs::create_dir_all(root)?;
        // Not canonicalize: the shell link API rejects \\?\ paths.
        let root = std::path::absolute(root)?;
        let file = root.join(TEST_REGISTRY_ID_FILE);
        let id = match fs::read_to_string(&file) {
            Ok(id) => id.trim().to_owned(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let id = random_id()?;
                fs::write(&file, &id)?;
                id
            }
            Err(error) => return Err(error),
        };
        Ok(Self {
            paths: Paths::sandbox(&root),
            registry: Registry::sandbox(&id)?,
            test_root: Some(root),
        })
    }

    pub fn select(test_root: Option<&Path>) -> io::Result<Self> {
        test_root.map_or_else(Self::production, Self::test)
    }

    /// Applies a `/DIR` override. In a test root it must stay inside that root.
    pub fn with_install_dir(mut self, dir: Option<PathBuf>) -> io::Result<Self> {
        if let Some(dir) = dir {
            let dir = normalize(&dir)?;
            check_install_dir(&dir)?;
            if let Some(root) = &self.test_root
                && !is_inside(&dir, root)?
            {
                return Err(io::Error::other(
                    "In test mode /DIR must be inside the test root",
                ));
            }
            self.paths.install_dir = dir;
        }
        Ok(self)
    }
}

/// An install folder must be a folder inside another one with a name that can be written as text:
/// a drive or share root, or a name that is not valid Unicode, cannot be installed into.
fn check_install_dir(dir: &Path) -> io::Result<()> {
    let named = dir.parent().is_some() && dir.file_name().is_some_and(|n| n.to_str().is_some());
    if named {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "The install folder must be a named folder: {}",
                dir.display()
            ),
        ))
    }
}

#[cfg(test)]
mod install_dir_tests {
    use super::*;

    #[test]
    fn a_root_or_a_nameless_path_is_not_an_install_folder() {
        for root in ["C:\\", "\\\\server\\share\\"] {
            assert!(check_install_dir(Path::new(root)).is_err(), "{root}");
        }
        assert!(check_install_dir(Path::new("C:\\Apps\\Lanterna")).is_ok());
    }
}
