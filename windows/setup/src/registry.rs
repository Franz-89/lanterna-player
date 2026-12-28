//! Lanterna's per-user registration and the corresponding uninstall actions.
use std::io;
use std::path::Path;

use lanterna_core::media::formats::{
    AUDIO_EXTENSIONS, IMAGE_EXTENSIONS, MODEL_EXTENSIONS, VIDEO_EXTENSIONS,
};
use windows::Win32::Foundation::{ERROR_MORE_DATA, WIN32_ERROR};
use windows::Win32::System::Registry::*;
use windows::core::PCWSTR;

use crate::InstallOptions;
use crate::win::{wide, win32};

pub const PRODUCT_KEY: &str = r"Software\Lanterna";
pub const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Lanterna";
pub const INNO_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{3F807093-0794-4001-88B8-4DE4A6C9125B}_is1";
/// Where the user's own environment variables are.
const ENVIRONMENT_KEY: &str = "Environment";
const PATH_VALUE: &str = "Path";
const CLASSES: &str = r"Software\Classes";
const APPLICATION: &str = r"Software\Classes\Applications\lanterna.exe";
const CAPABILITIES: &str = r"Software\Lanterna\Capabilities";
const REGISTERED: &str = r"Software\RegisteredApplications";
const VIDEO: &str = "Lanterna.VideoFile";
const AUDIO: &str = "Lanterna.AudioFile";
const VIDEO_360: &str = "Lanterna.Video360File";
const IMAGE: &str = "Lanterna.ImageFile";
const IMAGE_360: &str = "Lanterna.Image360File";
const MODEL: &str = "Lanterna.ModelFile";
/// Video extensions that belong to `VIDEO_360` instead of `VIDEO` (Insta360 and DJI 360 containers).
const VIDEO_360_EXTENSIONS: &[&str] = &["insv", "osv"];
/// Picture extensions that belong to `IMAGE_360` instead of `IMAGE` (Insta360 photos).
const IMAGE_360_EXTENSIONS: &[&str] = &["insp"];
/// Resource ids of the icons in lanterna.exe (windows/lanterna.rc). The registry refers to them by
/// negative id, which does not depend on the order of the resources.
const ICON_FILE_VIDEO: u32 = 2;
const ICON_FILE_AUDIO: u32 = 3;
const ICON_FILE_VIDEO_360: u32 = 4;
const ICON_FILE_IMAGE: u32 = 5;
const ICON_FILE_MODEL: u32 = 6;
const ICON_FILE_IMAGE_360: u32 = 7;

/// Formats that another program normally edits (drawings, Photoshop files, Blender files). Lanterna is
/// listed in their "Open with" menu only; it is not offered on the Default apps page for them.
pub const OPEN_WITH_ONLY_EXTENSIONS: &[&str] = &["svg", "svgz", "psd", "blend"];

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Value {
    String(String),
    Dword(u32),
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Entry {
    pub key: String,
    pub name: String,
    pub value: Value,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Removal {
    Value(String, String),
    Tree(String),
    EmptyKey(String),
}

fn extensions() -> impl Iterator<Item = (String, &'static str)> {
    let progid = |ext: &str| {
        if VIDEO_360_EXTENSIONS.contains(&ext) {
            VIDEO_360
        } else {
            VIDEO
        }
    };
    let video = VIDEO_EXTENSIONS
        .iter()
        .map(move |ext| (format!(".{ext}"), progid(ext)));
    let image = IMAGE_EXTENSIONS.iter().map(move |ext| {
        let id = if IMAGE_360_EXTENSIONS.contains(ext) {
            IMAGE_360
        } else {
            IMAGE
        };
        (format!(".{ext}"), id)
    });
    let others = [(AUDIO, AUDIO_EXTENSIONS), (MODEL, MODEL_EXTENSIONS)]
        .into_iter()
        .flat_map(|(id, list)| list.iter().map(move |ext| (format!(".{ext}"), id)));
    video.chain(image).chain(others)
}

/// Values an older install wrote that the current plan replaces: the 360 extensions used to list
/// the video or picture ProgID.
pub fn stale_values() -> Vec<Removal> {
    let video = VIDEO_360_EXTENSIONS.iter().map(|ext| (ext, VIDEO));
    let image = IMAGE_360_EXTENSIONS.iter().map(|ext| (ext, IMAGE));
    video
        .chain(image)
        .map(|(ext, id)| Removal::Value(open_with(&format!(".{ext}")), id.into()))
        .collect()
}

fn exe_icon(exe: &Path, id: u32) -> String {
    format!(r#""{}",-{id}"#, exe.display())
}

fn open_with(ext: &str) -> String {
    format!(r"{CLASSES}\{ext}\OpenWithProgids")
}

/// All values the installed player and the Windows shell use.
pub fn install_plan(
    dir: &Path,
    options: &InstallOptions,
    version: &str,
    size_kib: u32,
) -> Vec<Entry> {
    let exe = dir.join("lanterna.exe");
    let uninstaller = dir.join("lanterna-uninstall.exe");
    let command = format!(r#""{}" "%1""#, exe.display());
    let icon = format!(r#""{}",0"#, exe.display());
    let uninstall = format!(r#""{}""#, uninstaller.display());
    let mut entries = Vec::new();
    let mut string = |key: &str, name: &str, data: &str| {
        entries.push(Entry {
            key: key.into(),
            name: name.into(),
            value: Value::String(data.into()),
        })
    };
    for (id, description, class_icon) in [
        (
            VIDEO,
            &options.file_type_video,
            exe_icon(&exe, ICON_FILE_VIDEO),
        ),
        (
            AUDIO,
            &options.file_type_audio,
            exe_icon(&exe, ICON_FILE_AUDIO),
        ),
        (
            VIDEO_360,
            &options.file_type_video_360,
            exe_icon(&exe, ICON_FILE_VIDEO_360),
        ),
        (
            IMAGE,
            &options.file_type_image,
            exe_icon(&exe, ICON_FILE_IMAGE),
        ),
        (
            IMAGE_360,
            &options.file_type_image_360,
            exe_icon(&exe, ICON_FILE_IMAGE_360),
        ),
        (
            MODEL,
            &options.file_type_model,
            exe_icon(&exe, ICON_FILE_MODEL),
        ),
    ] {
        let key = format!(r"{CLASSES}\{id}");
        string(&key, "", description);
        string(&key, "FriendlyTypeName", description);
        string(&format!(r"{key}\DefaultIcon"), "", &class_icon);
        string(&format!(r"{key}\shell\open"), "FriendlyAppName", "Lanterna");
        string(&format!(r"{key}\shell\open\command"), "", &command);
    }
    string(APPLICATION, "FriendlyAppName", "Lanterna");
    string(&format!(r"{APPLICATION}\DefaultIcon"), "", &icon);
    string(&format!(r"{APPLICATION}\shell\open\command"), "", &command);
    for (ext, id) in extensions() {
        string(&open_with(&ext), id, "");
        string(&format!(r"{APPLICATION}\SupportedTypes"), &ext, "");
        if !OPEN_WITH_ONLY_EXTENSIONS.contains(&&ext[1..]) {
            string(&format!(r"{CAPABILITIES}\FileAssociations"), &ext, id);
        }
    }
    string(PRODUCT_KEY, "Language", &options.language);
    string(CAPABILITIES, "ApplicationName", "Lanterna");
    string(
        CAPABILITIES,
        "ApplicationDescription",
        &options.app_description,
    );
    string(REGISTERED, "Lanterna", CAPABILITIES);
    string(UNINSTALL_KEY, "DisplayName", "Lanterna");
    string(UNINSTALL_KEY, "DisplayVersion", version);
    string(UNINSTALL_KEY, "Publisher", "Lanterna");
    string(UNINSTALL_KEY, "DisplayIcon", &icon);
    string(UNINSTALL_KEY, "InstallLocation", &dir.display().to_string());
    string(UNINSTALL_KEY, "UninstallString", &uninstall);
    string(
        UNINSTALL_KEY,
        "QuietUninstallString",
        &format!("{uninstall} /VERYSILENT"),
    );
    for (key, name, data) in [
        (PRODUCT_KEY, "AutoUpdate", u32::from(options.auto_update)),
        (UNINSTALL_KEY, "EstimatedSize", size_kib),
        (UNINSTALL_KEY, "NoModify", 1),
        (UNINSTALL_KEY, "NoRepair", 1),
    ] {
        entries.push(Entry {
            key: key.into(),
            name: name.into(),
            value: Value::Dword(data),
        });
    }
    entries
}

/// Inno's ownership rules, plus the language value and the new uninstall entry.
pub fn uninstall_plan() -> Vec<Removal> {
    let mut removals: Vec<_> = extensions()
        .map(|(ext, id)| Removal::Value(open_with(&ext), id.into()))
        .collect();
    // Install creates these keys when they are missing; remove the ones that end up empty. A key
    // another program uses still holds something, and `EmptyKey` leaves it alone.
    for (ext, _) in extensions() {
        removals.push(Removal::EmptyKey(open_with(&ext)));
        removals.push(Removal::EmptyKey(format!(r"{CLASSES}\{ext}")));
    }
    removals.extend([
        Removal::Tree(format!(r"{CLASSES}\{VIDEO}")),
        Removal::Tree(format!(r"{CLASSES}\{AUDIO}")),
        Removal::Tree(format!(r"{CLASSES}\{VIDEO_360}")),
        Removal::Tree(format!(r"{CLASSES}\{IMAGE}")),
        Removal::Tree(format!(r"{CLASSES}\{IMAGE_360}")),
        Removal::Tree(format!(r"{CLASSES}\{MODEL}")),
        Removal::Tree(APPLICATION.into()),
        Removal::Tree(CAPABILITIES.into()),
        Removal::Value(PRODUCT_KEY.into(), "AutoUpdate".into()),
        Removal::Value(PRODUCT_KEY.into(), "Language".into()),
        Removal::EmptyKey(PRODUCT_KEY.into()),
        Removal::Value(REGISTERED.into(), "Lanterna".into()),
        Removal::Tree(UNINSTALL_KEY.into()),
    ]);
    removals
}

/// An entry of `PATH` as Windows compares folders: no quotes, no final separator, any case.
fn path_entry(entry: &str) -> String {
    let entry = entry.trim().trim_matches('"').replace('/', r"\");
    entry.trim_end_matches('\\').to_lowercase()
}

/// `current`, a `PATH` value, with `dir` added after it; `None` when it is there already, or when
/// its name cannot be one entry. Every other character stays as it is.
pub fn path_with(current: &str, dir: &Path) -> Option<String> {
    let dir = dir.to_str().filter(|text| !text.contains(';'))?;
    let wanted = path_entry(dir);
    if current.split(';').any(|entry| path_entry(entry) == wanted) {
        return None;
    }
    Some(if current.is_empty() {
        dir.to_owned()
    } else if current.ends_with(';') {
        format!("{current}{dir};")
    } else {
        format!("{current};{dir}")
    })
}

/// `current` without the entries that name `dir`; `None` when there is none.
pub fn path_without(current: &str, dir: &Path) -> Option<String> {
    let wanted = path_entry(dir.to_str()?);
    let entries: Vec<&str> = current.split(';').collect();
    let kept: Vec<&str> = entries
        .iter()
        .copied()
        .filter(|entry| path_entry(entry) != wanted)
        .collect();
    (kept.len() < entries.len()).then(|| kept.join(";"))
}

/// The text of a string value, without the NULs that end it; `None` when it is not whole text.
fn path_text(bytes: &[u8]) -> Option<String> {
    let (pairs, odd) = bytes.as_chunks::<2>();
    if !odd.is_empty() {
        return None;
    }
    let mut units: Vec<u16> = pairs.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
    while units.last() == Some(&0) {
        units.pop();
    }
    if units.contains(&0) {
        return None;
    }
    String::from_utf16(&units).ok()
}

#[derive(Clone, Debug)]
pub struct Registry {
    prefix: String,
}

pub(crate) struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // This is an owned handle returned by RegOpenKeyExW or RegCreateKeyExW.
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

struct RawValue {
    kind: REG_VALUE_TYPE,
    bytes: Vec<u8>,
}

impl Registry {
    pub fn current_user() -> Self {
        Self {
            prefix: String::new(),
        }
    }

    /// All reads and writes are scoped beneath HKCU\Software\LanternaSetupTest\<id>.
    pub fn sandbox(id: &str) -> io::Result<Self> {
        if id.is_empty() || !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid registry sandbox ID",
            ));
        }
        Ok(Self {
            prefix: format!(r"Software\LanternaSetupTest\{id}"),
        })
    }

    pub(crate) fn is_production(&self) -> bool {
        self.prefix.is_empty()
    }

    /// Deletes the private test subtree, including shared-key canaries created in it.
    pub fn clear_sandbox(&self) -> io::Result<()> {
        if self.is_production() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected a registry sandbox",
            ));
        }
        let prefix = wide(&self.prefix)?;
        // The subtree is the isolated prefix, never HKCU or HKCU\Software.
        missing_ok(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(prefix.as_ptr())) })
    }

    fn path(&self, key: &str) -> io::Result<Vec<u16>> {
        if key.is_empty() || key.split('\\').any(str::is_empty) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid registry key",
            ));
        }
        if self.is_production() {
            wide(key)
        } else {
            wide(format!(r"{}\{key}", self.prefix))
        }
    }

    fn open(&self, key: &str, access: REG_SAM_FLAGS) -> io::Result<Option<Key>> {
        let path = self.path(key)?;
        let mut handle = HKEY::default();
        // path is terminated and the output handle lives on the stack.
        let result = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(path.as_ptr()),
                None,
                access,
                &mut handle,
            )
        };
        optional(result).map(|exists| exists.then(|| Key(handle)))
    }

    fn create(&self, key: &str) -> io::Result<Key> {
        let path = self.path(key)?;
        let mut handle = HKEY::default();
        // path is terminated and the output handle lives on the stack.
        win32(unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(path.as_ptr()),
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut handle,
                None,
            )
        })?;
        Ok(Key(handle))
    }

    pub fn key_exists(&self, key: &str) -> io::Result<bool> {
        Ok(self.open(key, KEY_READ)?.is_some())
    }

    fn raw(&self, key: &str, name: &str) -> io::Result<Option<RawValue>> {
        let Some(key) = self.open(key, KEY_QUERY_VALUE)? else {
            return Ok(None);
        };
        let name = wide(name)?;
        loop {
            let mut size = 0;
            let name = PCWSTR(name.as_ptr());
            // Ask for the byte count without passing an output buffer.
            if !optional(unsafe {
                RegQueryValueExW(key.0, name, None, None, None, Some(&mut size))
            })? {
                return Ok(None);
            }
            let mut kind = REG_VALUE_TYPE::default();
            let mut bytes = vec![0; size as usize];
            // The buffer has the size passed to RegQueryValueExW.
            let result = unsafe {
                RegQueryValueExW(
                    key.0,
                    name,
                    None,
                    Some(&mut kind),
                    Some(bytes.as_mut_ptr()),
                    Some(&mut size),
                )
            };
            if result == ERROR_MORE_DATA {
                continue;
            }
            if !optional(result)? {
                return Ok(None);
            }
            bytes.truncate(size as usize);
            return Ok(Some(RawValue { kind, bytes }));
        }
    }

    pub fn get(&self, key: &str, name: &str) -> io::Result<Option<Value>> {
        Ok(self.raw(key, name)?.and_then(|raw| match raw.kind {
            REG_DWORD => raw
                .bytes
                .try_into()
                .ok()
                .map(u32::from_le_bytes)
                .map(Value::Dword),
            REG_SZ if raw.bytes.len().is_multiple_of(2) => {
                let units: Vec<_> = raw
                    .bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| u16::from_le_bytes(*pair))
                    .take_while(|unit| *unit != 0)
                    .collect();
                String::from_utf16(&units).ok().map(Value::String)
            }
            _ => None,
        }))
    }

    fn set_raw(&self, key: &str, name: &str, value: &RawValue) -> io::Result<()> {
        let name = wide(name)?;
        let key = self.create(key)?;
        // The registry copies the supplied bytes synchronously.
        win32(unsafe {
            RegSetValueExW(
                key.0,
                PCWSTR(name.as_ptr()),
                None,
                value.kind,
                Some(&value.bytes),
            )
        })
    }

    pub fn set(&self, entry: &Entry) -> io::Result<()> {
        let value = match &entry.value {
            Value::String(text) => RawValue {
                kind: REG_SZ,
                bytes: wide(text)?.into_iter().flat_map(u16::to_le_bytes).collect(),
            },
            Value::Dword(value) => RawValue {
                kind: REG_DWORD,
                bytes: value.to_le_bytes().to_vec(),
            },
        };
        self.set_raw(&entry.key, &entry.name, &value)
    }

    pub fn remove(&self, action: &Removal) -> io::Result<()> {
        match action {
            Removal::Value(key, name) => {
                let Some(key) = self.open(key, KEY_SET_VALUE)? else {
                    return Ok(());
                };
                let name = wide(name)?;
                // The value name is valid UTF-16 for the duration of the call.
                missing_ok(unsafe { RegDeleteValueW(key.0, PCWSTR(name.as_ptr())) })
            }
            Removal::Tree(key) => {
                let path = self.path(key)?;
                // The path is scoped to the configured registry root.
                missing_ok(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(path.as_ptr())) })
            }
            Removal::EmptyKey(key) => {
                let Some(handle) = self.open(key, KEY_READ)? else {
                    return Ok(());
                };
                let (mut keys, mut values) = (0, 0);
                // Only the two counts are requested from the open key.
                win32(unsafe {
                    RegQueryInfoKeyW(
                        handle.0,
                        None,
                        None,
                        None,
                        Some(&mut keys),
                        None,
                        None,
                        Some(&mut values),
                        None,
                        None,
                        None,
                        None,
                    )
                })?;
                if keys != 0 || values != 0 {
                    return Ok(());
                }
                let path = self.path(key)?;
                // RegDeleteKeyExW also refuses to delete a key that has subkeys.
                missing_ok(unsafe {
                    RegDeleteKeyExW(HKEY_CURRENT_USER, PCWSTR(path.as_ptr()), 0, None)
                })
            }
        }
    }

    /// The user's `PATH` and the type it is stored with, `None` when there is none. A value of
    /// another type, or that is not whole text, is an error: it must not be written over.
    pub(crate) fn user_path(&self) -> io::Result<Option<(REG_VALUE_TYPE, String)>> {
        let Some(raw) = self.raw(ENVIRONMENT_KEY, PATH_VALUE)? else {
            return Ok(None);
        };
        let text = path_text(&raw.bytes).filter(|_| matches!(raw.kind, REG_SZ | REG_EXPAND_SZ));
        match text {
            Some(text) => Ok(Some((raw.kind, text))),
            None => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the value is not a text that can be changed safely",
            )),
        }
    }

    /// Writes what `change` makes of the user's `PATH`, keeping the type of the value; a missing
    /// one is created as `REG_EXPAND_SZ`. Gives whether anything was written.
    pub(crate) fn edit_user_path(
        &self,
        change: impl FnOnce(&str) -> Option<String>,
    ) -> io::Result<bool> {
        let (kind, current) = self
            .user_path()?
            .unwrap_or_else(|| (REG_EXPAND_SZ, String::new()));
        let Some(new) = change(&current) else {
            return Ok(false);
        };
        let bytes = wide(new)?.into_iter().flat_map(u16::to_le_bytes).collect();
        self.set_raw(ENVIRONMENT_KEY, PATH_VALUE, &RawValue { kind, bytes })?;
        Ok(true)
    }

    /// Rolls back values already written if any registration step fails.
    pub(crate) fn register(
        &self,
        entries: &[Entry],
        finalize: impl FnOnce() -> io::Result<()>,
    ) -> Result<(), (io::Error, bool)> {
        let unchanged = |error| (error, true);
        let previous = entries
            .iter()
            .map(|e| self.raw(&e.key, &e.name))
            .collect::<io::Result<Vec<_>>>()
            .map_err(unchanged)?;
        let mut absent_keys = std::collections::BTreeSet::new();
        for entry in entries {
            for (end, _) in entry.key.match_indices('\\').chain([(entry.key.len(), "")]) {
                let key = &entry.key[..end];
                if !absent_keys.contains(key) && !self.key_exists(key).map_err(unchanged)? {
                    absent_keys.insert(key.to_owned());
                }
            }
        }
        let mut attempted = 0;
        let result = entries
            .iter()
            .try_for_each(|entry| {
                attempted += 1;
                self.set(entry).map_err(|error| {
                    io::Error::new(
                        error.kind(),
                        format!("registering {}\\{}: {error}", entry.key, entry.name),
                    )
                })
            })
            .and_then(|()| finalize());
        let Err(error) = result else { return Ok(()) };
        let mut restored = true;
        for (entry, old) in entries[..attempted].iter().zip(&previous).rev() {
            let result = match old {
                Some(value) => self.set_raw(&entry.key, &entry.name, value),
                None => self.remove(&Removal::Value(entry.key.clone(), entry.name.clone())),
            };
            if let Err(rollback) = result {
                restored = false;
                log::error!(
                    "Could not restore registry value {}\\{}: {rollback}",
                    entry.key,
                    entry.name
                );
            }
        }
        for key in absent_keys.into_iter().rev() {
            if let Err(rollback) = self.remove(&Removal::EmptyKey(key.clone())) {
                restored = false;
                log::error!("Could not restore registry key {key}: {rollback}");
            }
        }
        Err((error, restored))
    }
}

fn optional(status: WIN32_ERROR) -> io::Result<bool> {
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
    if matches!(status, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) {
        Ok(false)
    } else {
        win32(status).map(|()| true)
    }
}

fn missing_ok(status: WIN32_ERROR) -> io::Result<()> {
    optional(status).map(|_| ())
}
