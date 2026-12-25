//! The file picker: opens the system dialog on its own thread and hands the choice back.

use crate::input::text_of;
use crate::platform::util::wide;
use crate::strings;
use lanterna_core::convert::input_formats;
use lanterna_core::media::formats::{KindFormats, SUBTITLE_EXTENSIONS, openable};
use lanterna_kit::platform::com::Apartment;
use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoTaskMemFree,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_ALLOWMULTISELECT, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST,
    FOS_PICKFOLDERS, FileOpenDialog, FileSaveDialog, IFileOpenDialog, IFileSaveDialog, IShellItem,
    SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::PCWSTR;

/// Paths picked in the dialog, waiting for the UI thread to collect them. Several media files make
/// one playlist, as on macOS; a subtitle pick is always one file.
static PICKED: Mutex<Option<(PickKind, Vec<PathBuf>)>> = Mutex::new(None);

pub fn take_picked() -> Option<(PickKind, Vec<PathBuf>)> {
    PICKED.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Opens the file dialog on a worker thread; posts `message` to `hwnd` when a file was chosen.
pub fn pick_file(hwnd: HWND, message: u32, kind: PickKind) {
    pick(hwnd, message, kind, None);
}

/// The same for a folder, with the dialog starting in `start` when there is one.
pub fn pick_folder(hwnd: HWND, message: u32, kind: PickKind, start: Option<PathBuf>) {
    pick(hwnd, message, kind, start);
}

fn pick(hwnd: HWND, message: u32, kind: PickKind, start: Option<PathBuf>) {
    let raw = hwnd.0 as isize;
    let spawned = std::thread::Builder::new()
        .name("lanterna-open-dialog".into())
        .spawn(move || {
            let owner = HWND(raw as *mut _);
            match show(owner, kind, start) {
                Ok(paths) if !paths.is_empty() => {
                    *PICKED.lock().unwrap_or_else(|e| e.into_inner()) = Some((kind, paths));
                    // SAFETY: posting to a window handle; a destroyed window only makes the call fail.
                    unsafe {
                        let _ = PostMessageW(Some(owner), message, WPARAM(0), LPARAM(0));
                    }
                }
                Ok(_) => {}
                Err(e) => log::warn!("open dialog failed: {e}"),
            }
        });
    if let Err(e) = spawned {
        log::warn!("cannot start the open dialog thread: {e}");
    }
}

/// The filter pattern of a list of extensions, as the dialog takes it (`*.mkv;*.mp4`).
fn pattern(extensions: &[&str]) -> String {
    extensions
        .iter()
        .map(|e| format!("*.{e}"))
        .collect::<Vec<_>>()
        .join(";")
}

/// The media filters: "all media files" (the union of the kinds) first, then one entry per openable kind
/// in core's order, labelled by its catalog key.
fn media_filters() -> Vec<(&'static str, String)> {
    filters_of(strings::media_files(), &openable())
}

fn filters_of(all_name: &'static str, kinds: &[KindFormats]) -> Vec<(&'static str, String)> {
    let all = kinds
        .iter()
        .map(|formats| pattern(formats.extensions))
        .collect::<Vec<_>>()
        .join(";");
    let mut types = vec![(all_name, all)];
    types.extend(kinds.iter().map(|formats| {
        (
            strings::text_by_id(formats.label_key).unwrap_or(formats.label_key),
            pattern(formats.extensions),
        )
    }));
    types
}

fn filter_specs(kind: PickKind) -> Vec<(&'static str, String)> {
    let mut types = if kind == PickKind::Media {
        media_filters()
    } else if kind == PickKind::ConvertFiles {
        filters_of(strings::media_files(), &input_formats())
    } else if kind == PickKind::Lut {
        vec![(strings::text(strings::Key::LutFiles), "*.cube".into())]
    } else {
        vec![(strings::subtitle_files(), pattern(SUBTITLE_EXTENSIONS))]
    };
    types.push((strings::all_files(), "*.*".into()));
    types
}

fn show(
    owner: HWND,
    kind: PickKind,
    start: Option<PathBuf>,
) -> windows::core::Result<Vec<PathBuf>> {
    // SAFETY: COM is initialised for this thread and released before returning; all strings
    // handed to the dialog outlive the calls that use them.
    unsafe {
        let apartment = Apartment::enter_best_effort(COINIT_APARTMENTTHREADED);
        let result = (|| {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let folder = matches!(kind, PickKind::ConvertFolder | PickKind::ConvertTarget);
            let types = if folder {
                Vec::new()
            } else {
                filter_specs(kind)
            };
            let types: Vec<_> = types
                .into_iter()
                .map(|(name, spec)| (wide(name), wide(&spec)))
                .collect();
            let filters: Vec<_> = types
                .iter()
                .map(|(name, spec)| COMDLG_FILTERSPEC {
                    pszName: PCWSTR(name.as_ptr()),
                    pszSpec: PCWSTR(spec.as_ptr()),
                })
                .collect();
            if !folder {
                dialog.SetFileTypes(&filters)?;
                dialog.SetFileTypeIndex(1)?;
            }
            if let Some(start) = start {
                let name = wide_path(&start);
                let item: windows::core::Result<IShellItem> =
                    SHCreateItemFromParsingName(PCWSTR(name.as_ptr()), None);
                // A folder that is gone leaves the dialog where it would open by itself.
                if let Ok(item) = item {
                    let _ = dialog.SetFolder(&item);
                }
            }
            let title = wide(match kind {
                PickKind::Media => strings::open_dialog_title(),
                PickKind::Lut => strings::text(strings::Key::LoadLutTitle),
                PickKind::Subtitles => strings::load_subtitles_title(),
                PickKind::ConvertFiles => text_of("convert_add_files"),
                PickKind::ConvertFolder => text_of("convert_add_folder"),
                PickKind::ConvertTarget => text_of("convert_choose_folder"),
            });
            dialog.SetTitle(PCWSTR(title.as_ptr()))?;
            let options = dialog.GetOptions()?;
            let multiple = if matches!(kind, PickKind::Media | PickKind::ConvertFiles) {
                FOS_ALLOWMULTISELECT
            } else if folder {
                FOS_PICKFOLDERS
            } else {
                Default::default()
            };
            dialog.SetOptions(options | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | multiple)?;
            if dialog.Show(Some(owner)).is_err() {
                return Ok(Vec::new()); // cancelled
            }
            let items = dialog.GetResults()?;
            let mut paths = Vec::new();
            for i in 0..items.GetCount()? {
                let name = items.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?;
                paths.push(path_from_wide(name.as_wide()));
                CoTaskMemFree(Some(name.0 as *const _));
            }
            Ok(paths)
        })();
        drop(apartment);
        result
    }
}

/// The system's save dialog over `owner`, in `folder`, with `suggested` as the name and the filters of
/// `(label, pattern)`; it asks before an existing file is replaced. A file typed without extension
/// gets the one of the filter chosen. `None` when cancelled or when the dialog cannot be shown.
/// The call blocks until the dialog closes, so it belongs to a thread of its own.
pub fn save_file(
    owner: HWND,
    folder: Option<&Path>,
    suggested: &str,
    filters: &[(&str, &str)],
) -> Option<PathBuf> {
    // SAFETY: COM is initialised for this thread and released before returning; all strings
    // handed to the dialog outlive the calls that use them.
    unsafe {
        let apartment = Apartment::enter_best_effort(COINIT_APARTMENTTHREADED);
        let result = (|| -> windows::core::Result<Option<PathBuf>> {
            let dialog: IFileSaveDialog =
                CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
            let types: Vec<_> = filters
                .iter()
                .map(|(name, spec)| (wide(name), wide(spec)))
                .collect();
            let specs: Vec<_> = types
                .iter()
                .map(|(name, spec)| COMDLG_FILTERSPEC {
                    pszName: PCWSTR(name.as_ptr()),
                    pszSpec: PCWSTR(spec.as_ptr()),
                })
                .collect();
            dialog.SetFileTypes(&specs)?;
            dialog.SetFileTypeIndex(1)?;
            let first = filters.first().map_or("", |(_, spec)| spec);
            let extension = wide(first.trim_start_matches("*."));
            dialog.SetDefaultExtension(PCWSTR(extension.as_ptr()))?;
            let name = wide(suggested);
            dialog.SetFileName(PCWSTR(name.as_ptr()))?;
            // In place of the folder Windows remembers. A folder it cannot read leaves that one.
            if let Some(folder) = folder {
                let folder: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
                if let Ok(item) =
                    SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(folder.as_ptr()), None)
                {
                    dialog.SetFolder(&item)?;
                }
            }
            let options = dialog.GetOptions()?;
            dialog.SetOptions(options | FOS_FORCEFILESYSTEM | FOS_OVERWRITEPROMPT)?;
            if dialog.Show(Some(owner)).is_err() {
                return Ok(None); // cancelled
            }
            let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let path = path_from_wide(name.as_wide());
            CoTaskMemFree(Some(name.0 as *const _));
            Ok(Some(path))
        })();
        drop(apartment);
        result.unwrap_or_else(|e| {
            log::warn!("save dialog failed: {e}");
            None
        })
    }
}

/// A path as the file system holds it. NTFS allows unpaired surrogates in names, which a `String`
/// cannot carry: converting through UTF-8 would drop the file.
fn path_from_wide(wide: &[u16]) -> PathBuf {
    PathBuf::from(OsString::from_wide(wide))
}

fn wide_path(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// What the open dialog is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickKind {
    Media,
    Subtitles,
    /// A `.cube` colour table.
    Lut,
    /// Files to add to the conversion list.
    ConvertFiles,
    /// A folder whose files are added to the conversion list.
    ConvertFolder,
    /// The folder the converted files are saved in.
    ConvertTarget,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_with_an_unpaired_surrogate_is_kept() {
        let mut wide: Vec<u16> = "C:/v/".encode_utf16().collect();
        wide.push(0xD800);
        wide.extend("x.mkv".encode_utf16());
        let path = path_from_wide(&wide);
        assert!(String::from_utf16(&wide).is_err());
        assert_eq!(path.as_os_str().encode_wide().collect::<Vec<_>>(), wide);
    }

    #[test]
    fn media_filters_follow_the_openable_kinds_and_put_them_in_all_media() {
        strings::set_language(strings::Lang::En);
        let kinds = openable();
        let specs = filter_specs(PickKind::Media);
        assert_eq!(specs.len(), kinds.len() + 2);
        assert_eq!(specs[0].0, "All media files");
        assert_eq!(specs[specs.len() - 1].0, "All files");
        for (formats, spec) in kinds.iter().zip(&specs[1..]) {
            assert_eq!(Some(spec.0), strings::text_by_id(formats.label_key));
            assert_ne!(
                spec.0, formats.label_key,
                "no label for {}",
                formats.label_key
            );
            for ext in formats.extensions {
                let pat = format!("*.{ext}");
                assert!(specs[0].1.contains(&pat), "all media missing {pat}");
                assert!(spec.1.contains(&pat), "{} filter missing {pat}", spec.0);
            }
        }
        assert_eq!(specs[1].0, "Video");
        assert_eq!(specs[3].0, "Images");
    }
}
