//! Finding the Blender that is installed. Only places that belong to an installation are looked at:
//! never the folder of the model, the current folder, or a relative entry of `PATH`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::BlenderCommand as Command;

/// Where Blender is on this system, or `None` when it is not installed (or this is a sandbox that cannot
/// run host programs).
pub(crate) fn find() -> Option<Command> {
    #[cfg(debug_assertions)]
    if let Some(own) = std::env::var_os("LANTERNA_BLENDER").map(PathBuf::from)
        && own.is_absolute()
        && own.is_file()
    {
        return Some(Command::of_program(own));
    }
    system().map(|(program, flatpak)| Command::new(program, flatpak))
}

/// Whether this is Lanterna's own Flatpak, which cannot run programs of the host and does not ask to.
pub(crate) fn sandboxed() -> bool {
    cfg!(target_os = "linux") && Path::new("/.flatpak-info").exists()
}

#[cfg(windows)]
fn system() -> Option<(PathBuf, Option<String>)> {
    windows_candidates()
        .into_iter()
        .find(|p| p.is_absolute() && p.is_file())
        .map(|p| (p, None))
}

#[cfg(target_os = "macos")]
fn system() -> Option<(PathBuf, Option<String>)> {
    let home = dirs::home_dir();
    let mut candidates: Vec<PathBuf> = launch_services_apps()
        .into_iter()
        .filter(|app| in_applications_folder(app, home.as_deref()))
        .map(|app| app.join("Contents/MacOS/Blender"))
        .collect();
    candidates.push("/Applications/Blender.app/Contents/MacOS/Blender".into());
    if let Some(home) = &home {
        candidates.push(home.join("Applications/Blender.app/Contents/MacOS/Blender"));
    }
    candidates.extend(in_path("blender"));
    candidates
        .into_iter()
        .find(|p| p.is_absolute() && p.is_file())
        .map(|p| (p, None))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn system() -> Option<(PathBuf, Option<String>)> {
    if sandboxed() {
        return None;
    }
    if let Some(found) = in_path("blender").into_iter().find(|p| p.is_file()) {
        return Some((found, None));
    }
    let flatpak = in_path("flatpak").into_iter().find(|p| p.is_file())?;
    flatpak_app_installed(&flatpak).then(|| (flatpak, Some(FLATPAK_APP.to_string())))
}

#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) const FLATPAK_APP: &str = "org.blender.Blender";

#[cfg(all(unix, not(target_os = "macos")))]
fn flatpak_app_installed(flatpak: &Path) -> bool {
    std::process::Command::new(flatpak)
        .args(["info", FLATPAK_APP])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// The files called `name` in the absolute folders of `PATH`, in order.
#[cfg(unix)]
fn in_path(name: &str) -> Vec<PathBuf> {
    let Some(path) = std::env::var_os("PATH") else {
        return Vec::new();
    };
    std::env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .collect()
}

/// Whether the application bundle `app` is a child of `/Applications` or of `<home>/Applications`, or one
/// folder deeper (`/Applications/Blender/Blender.app`). An app that Spotlight finds anywhere else (a
/// download, the folder of a file the user was sent) is not started: macOS would not check it with
/// Gatekeeper when a program starts it.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn in_applications_folder(app: &Path, home: Option<&Path>) -> bool {
    let mut roots = vec![PathBuf::from("/Applications")];
    roots.extend(home.map(|h| h.join("Applications")));
    roots.iter().any(|root| {
        app.strip_prefix(root).is_ok_and(|rest| {
            let names: Vec<_> = rest.components().collect();
            (1..=2).contains(&names.len())
                && names
                    .iter()
                    .all(|c| matches!(c, std::path::Component::Normal(_)))
        })
    })
}

/// The applications LaunchServices knows by Blender's bundle identifier.
#[cfg(target_os = "macos")]
fn launch_services_apps() -> Vec<PathBuf> {
    let Ok(out) = std::process::Command::new("/usr/bin/mdfind")
        .arg("kMDItemCFBundleIdentifier == 'org.blenderfoundation.blender'")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.extension().is_some_and(|e| e == "app"))
        .collect()
}

/// The program of the version of Blender the system opens `.blend` files with, the install folders
/// (the highest version first), Steam, and the Microsoft Store alias.
#[cfg(windows)]
fn windows_candidates() -> Vec<PathBuf> {
    let mut found = Vec::new();
    if let Some(program) = associated_program() {
        found.push(program);
    }
    if let Some(program) = registry::string(
        registry::Root::Machine,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\blender.exe",
        None,
    )
    .map(PathBuf::from)
    {
        found.push(program);
    }
    for var in ["ProgramFiles", "ProgramW6432"] {
        if let Some(root) = std::env::var_os(var) {
            found.extend(highest_first(&Path::new(&root).join("Blender Foundation")));
        }
    }
    let mut steam = Vec::new();
    if let Some(dir) = registry::string(
        registry::Root::User,
        r"Software\Valve\Steam",
        Some("SteamPath"),
    ) {
        steam.push(PathBuf::from(dir));
    }
    if let Some(root) = std::env::var_os("ProgramFiles(x86)") {
        steam.push(Path::new(&root).join("Steam"));
    }
    found.extend(
        steam
            .into_iter()
            .map(|dir| dir.join(r"steamapps\common\Blender\blender.exe")),
    );
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        found.push(Path::new(&local).join(r"Microsoft\WindowsApps\blender.exe"));
    }
    found
}

/// The `blender.exe` beside the program the `.blend` association opens: the launcher it names starts
/// Blender and goes, so it cannot be waited for.
#[cfg(windows)]
fn associated_program() -> Option<PathBuf> {
    let class = registry::string(registry::Root::Classes, ".blend", None)?;
    let command = registry::string(
        registry::Root::Classes,
        &format!(r"{class}\shell\open\command"),
        None,
    )?;
    let program = program_of_command(&command)?;
    Some(program.with_file_name("blender.exe"))
}

/// The program a shell command line starts: the first word, or what the first quotes hold.
#[cfg(any(windows, test))]
pub(crate) fn program_of_command(command: &str) -> Option<PathBuf> {
    let command = command.trim();
    let program = match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?,
        None => command.split_whitespace().next()?,
    };
    (!program.is_empty()).then(|| PathBuf::from(program))
}

/// `<root>\Blender <version>\blender.exe` for every version installed, the highest first.
#[cfg(any(windows, test))]
pub(crate) fn highest_first(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut versions: Vec<(Vec<u32>, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let numbers = name.strip_prefix("Blender ")?;
            let version = numbers
                .split('.')
                .map(|n| n.trim().parse::<u32>().ok())
                .collect::<Option<Vec<_>>>()?;
            Some((version, e.path().join("blender.exe")))
        })
        .collect();
    versions.sort_by(|a, b| b.0.cmp(&a.0));
    versions.into_iter().map(|(_, p)| p).collect()
}

/// The `major.minor` of the Blender at `program`, from the folder of that name its data lives in
/// (beside the program on Windows and in a portable build, in `Resources` in the macOS bundle, in
/// `share/blender` under the prefix of a system install).
pub(crate) fn version_of(program: &Path) -> Option<(u32, u32)> {
    let real = std::fs::canonicalize(program).unwrap_or_else(|_| program.to_path_buf());
    let dir = real.parent()?;
    let mut places = vec![dir.to_path_buf(), dir.join("../Resources")];
    if let Some(prefix) = dir.parent() {
        places.push(prefix.join("share/blender"));
    }
    places.push(PathBuf::from("/usr/share/blender"));
    places.iter().find_map(|p| version_folder(p))
}

fn version_folder(dir: &Path) -> Option<(u32, u32)> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let (major, minor) = name.split_once('.')?;
            Some((major.parse().ok()?, minor.parse().ok()?))
        })
        .max()
}

/// The folders Blender reads and writes its configuration in: all inside `home`, never the user's own.
pub(crate) fn user_folders(home: &Path) -> Vec<(OsString, PathBuf)> {
    [
        ("BLENDER_USER_CONFIG", "config"),
        ("BLENDER_USER_SCRIPTS", "scripts"),
        ("BLENDER_USER_DATAFILES", "datafiles"),
        ("BLENDER_USER_EXTENSIONS", "extensions"),
    ]
    .into_iter()
    .map(|(var, folder)| (OsString::from(var), home.join(folder)))
    .collect()
}

#[cfg(windows)]
mod registry {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_EXPAND_SZ,
        RRF_RT_REG_SZ, RegGetValueW,
    };
    use windows::core::PCWSTR;

    #[derive(Clone, Copy)]
    pub(super) enum Root {
        Classes,
        User,
        Machine,
    }

    /// The string value `value` (the default one when `None`) of `subkey`.
    #[allow(unsafe_code)]
    pub(super) fn string(root: Root, subkey: &str, value: Option<&str>) -> Option<String> {
        let root: HKEY = match root {
            Root::Classes => HKEY_CLASSES_ROOT,
            Root::User => HKEY_CURRENT_USER,
            Root::Machine => HKEY_LOCAL_MACHINE,
        };
        let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain(Some(0)).collect() };
        let subkey = wide(subkey);
        let value = value.map(wide);
        let mut buffer = vec![0u16; 1024];
        let mut size = (buffer.len() * 2) as u32;
        // SAFETY: both names are NUL-terminated; the buffer and its byte size are passed together.
        let err = unsafe {
            RegGetValueW(
                root,
                PCWSTR(subkey.as_ptr()),
                value
                    .as_ref()
                    .map_or(PCWSTR::null(), |v| PCWSTR(v.as_ptr())),
                RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ,
                None,
                Some(buffer.as_mut_ptr().cast()),
                Some(&mut size),
            )
        };
        if err != ERROR_SUCCESS {
            return None;
        }
        let units = (size as usize / 2).min(buffer.len());
        let text = String::from_utf16_lossy(&buffer[..units]);
        let text = text.trim_end_matches('\0').trim().to_string();
        (!text.is_empty()).then_some(text)
    }
}

#[cfg(test)]
mod tests;
