//! Opens the folder of a file with that file selected, or only the folder when the shell cannot
//! select it.

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use lanterna_kit::platform::com::Apartment;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoTaskMemFree};
use windows::Win32::UI::Shell::{SHOpenFolderAndSelectItems, SHParseDisplayName, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{PCWSTR, w};

/// Returns at once: the shell, which needs COM, is asked on a thread of its own. The path is handed
/// over as it is, never as part of a command line.
pub fn show_in_folder(file: PathBuf) {
    let spawned = std::thread::Builder::new()
        .name("lanterna-show-in-folder".into())
        .spawn(move || {
            if let Err(e) = show(&file) {
                log::warn!("cannot show the folder of a file: {e}");
            }
        });
    if let Err(e) = spawned {
        log::warn!("cannot start the thread that opens a folder: {e}");
    }
}

/// Longer than this, with its end, the shell takes no path.
const LONGEST: usize = 260;

/// The path with the separators the shell reads.
fn native(path: &Path) -> PathBuf {
    let units: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .map(|unit| match unit {
            0x2F => 0x5C,
            other => other,
        })
        .collect();
    OsString::from_wide(&units).into()
}

fn fits(path: &Path) -> bool {
    path.as_os_str().encode_wide().count() < LONGEST
}

/// What to do for `file`: the file to select, when the shell can take its path, and the folders
/// that may be opened in its place, the nearest first.
fn ways(file: &Path) -> (Option<PathBuf>, Vec<PathBuf>) {
    let file = native(file);
    let folders = file
        .ancestors()
        .skip(1)
        .filter(|dir| !dir.as_os_str().is_empty() && fits(dir))
        .map(Path::to_path_buf)
        .collect();
    (Some(file).filter(|file| fits(file)), folders)
}

fn show(file: &Path) -> windows::core::Result<()> {
    let (select, folders) = ways(file);
    // Initialised for this thread until the end of the call.
    let apartment = Apartment::enter_best_effort(COINIT_APARTMENTTHREADED);
    let result = match select
        .filter(|file| file.exists())
        .map(|file| select_in(&file))
    {
        Some(Ok(())) => Ok(()),
        failed => {
            if let Some(Err(e)) = failed {
                log::warn!("cannot select a file in its folder: {e}");
            }
            match folders.iter().find(|folder| folder.is_dir()) {
                Some(folder) => open(folder),
                None => {
                    log::warn!("cannot show a file: none of its folders is there");
                    Ok(())
                }
            }
        }
    };
    drop(apartment);
    result
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn select_in(file: &Path) -> windows::core::Result<()> {
    let name = wide(file);
    // SAFETY: the name is NUL terminated and outlives the call, and the item list the shell
    // allocates is freed once.
    unsafe {
        let mut item = std::ptr::null_mut();
        SHParseDisplayName(PCWSTR(name.as_ptr()), None, &mut item, 0, None)?;
        // With no child named, the folder of the item is opened and the item selected.
        let opened = SHOpenFolderAndSelectItems(item, None, 0);
        CoTaskMemFree(Some(item.cast_const().cast()));
        opened
    }
}

/// Opens a folder, known to be one: the verb asks for a window on it, never to run anything.
fn open(folder: &Path) -> windows::core::Result<()> {
    let name = wide(folder);
    // SAFETY: the name is NUL terminated and outlives the call.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("explore"),
            PCWSTR(name.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    // Above 32 it worked.
    if result.0 as usize > 32 {
        Ok(())
    } else {
        Err(windows::core::Error::from_thread())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separators_are_those_of_the_shell() {
        let (select, folders) = ways(Path::new(r"D:/music\new/song.wav"));
        assert_eq!(select, Some(PathBuf::from(r"D:\music\new\song.wav")));
        assert_eq!(folders[0], PathBuf::from(r"D:\music\new"));
    }

    #[test]
    fn a_path_too_long_to_select_opens_the_nearest_folder_that_is_not() {
        let deep = format!(r"D:\music\{}", "a".repeat(260));
        let (select, folders) = ways(&Path::new(&deep).join("song.wav"));
        assert_eq!(select, None);
        assert_eq!(folders[0], PathBuf::from(r"D:\music"));
        let long_name = Path::new(r"D:\music").join(format!("{}.wav", "a".repeat(255)));
        let (select, folders) = ways(&long_name);
        assert_eq!(select, None);
        assert_eq!(folders, [PathBuf::from(r"D:\music"), PathBuf::from(r"D:\")]);
    }
}
