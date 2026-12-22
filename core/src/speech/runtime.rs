//! Which `whisper-server` (or `llama-server`) to run on Linux and macOS. Several can exist on such a
//! system, so the choice is explicit and the first match wins:
//!
//! 1. `LANTERNA_WHISPER_SERVER`: a program named by the environment (tests, packagers);
//! 2. `whisper-server` beside the executable: what the Flatpak ships (built for the processor
//!    only, so it never uses the graphics card; macOS has none there);
//! 3. the engine downloaded earlier into the models folder;
//! 4. `whisper-server` on `PATH` (a distribution package; it may use the graphics card);
//! 5. otherwise the engine can be downloaded, except inside the Flatpak, which must not fetch
//!    programs (and has one beside the executable anyway).

use std::ffi::OsStr;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use super::catalog::{self, Component};

/// The environment variable that names the `whisper-server` to use.
pub const ENV_SERVER: &str = "LANTERNA_WHISPER_SERVER";

/// The environment variable that names the `llama-server` to use (translation).
pub const ENV_LLAMA: &str = "LANTERNA_LLAMA_SERVER";

const WHISPER: &str = "whisper-server";
const LLAMA: &str = "llama-server";

/// A `whisper-server` that can be started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Engine {
    pub exe: PathBuf,
    /// The program may use the graphics card; when false it is started for the processor only.
    pub gpu: bool,
}

/// What the search found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolution {
    Found(Engine),
    /// None is installed: this component can be downloaded (once the user agrees).
    Download(&'static Component),
    /// None is installed and none can be downloaded here.
    Unavailable,
}

/// Where to look; every input is given so that a test controls all of them.
pub struct Sources<'a> {
    /// The program searched for beside the executable and on `PATH`.
    pub program: &'static str,
    /// The name of the environment variable `env_server` comes from, for the log.
    pub env_name: &'static str,
    pub env_server: Option<&'a OsStr>,
    pub exe_dir: Option<&'a Path>,
    pub path_var: Option<&'a OsStr>,
    pub models: &'a Path,
    pub flatpak: bool,
    /// The engine for this system that can be downloaded, if there is one.
    pub component: Option<&'static Component>,
}

fn is_executable(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

pub fn resolve(src: &Sources) -> Resolution {
    if let Some(named) = src.env_server.filter(|v| !v.is_empty()) {
        let exe = PathBuf::from(named);
        if is_executable(&exe) {
            return Resolution::Found(Engine { exe, gpu: true });
        }
        log::warn!(
            "speech: {} names {}, which cannot be run",
            src.env_name,
            exe.display()
        );
    }
    if let Some(beside) = src
        .exe_dir
        .map(|d| d.join(src.program))
        .filter(|p| is_executable(p))
    {
        return Resolution::Found(Engine {
            exe: beside,
            gpu: true,
        });
    }
    // Inside the Flatpak only programs that came with the app run: nothing in its writable data
    // folder.
    if let Some(component) = src
        .component
        .filter(|c| !src.flatpak && c.installed(src.models))
    {
        component.adopt_unrecorded(src.models);
        return Resolution::Found(Engine {
            exe: component.main_file(src.models),
            gpu: true,
        });
    }
    let on_path = src.path_var.and_then(|v| {
        std::env::split_paths(v)
            // An empty or relative entry means the current folder, which must never supply the
            // engine.
            .filter(|d| d.is_absolute())
            .map(|d| d.join(src.program))
            .find(|p| is_executable(p))
    });
    if let Some(exe) = on_path {
        return Resolution::Found(Engine { exe, gpu: true });
    }
    match src.component {
        Some(component) if !src.flatpak => Resolution::Download(component),
        _ => Resolution::Unavailable,
    }
}

/// The Flatpak sandbox has `/.flatpak-info`.
pub fn in_flatpak() -> bool {
    Path::new("/.flatpak-info").exists()
}

/// Which program [`resolve_runtime_here`] looks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeKind {
    /// `whisper-server`, the engine of the recognition.
    Whisper,
    /// `llama-server`, the engine of the local translation. The Flatpak ships none and never downloads
    /// one, so the automatic translation is not available there.
    Llama,
}

/// [`resolve`] for this process and the models folder `models`, for the program `kind`.
pub fn resolve_runtime_here(models: &Path, kind: RuntimeKind) -> Resolution {
    match kind {
        RuntimeKind::Whisper => {
            resolve_program_here(models, WHISPER, ENV_SERVER, catalog::whisper_runtime())
        }
        RuntimeKind::Llama => {
            resolve_program_here(models, LLAMA, ENV_LLAMA, catalog::llama_runtime())
        }
    }
}

fn resolve_program_here(
    models: &Path,
    program: &'static str,
    env_name: &'static str,
    component: Option<&'static Component>,
) -> Resolution {
    let exe = std::env::current_exe().ok();
    resolve(&Sources {
        program,
        env_name,
        env_server: std::env::var_os(env_name).as_deref(),
        exe_dir: exe.as_deref().and_then(Path::parent),
        path_var: std::env::var_os("PATH").as_deref(),
        models,
        flatpak: in_flatpak(),
        component,
    })
}

#[cfg(test)]
mod tests;
