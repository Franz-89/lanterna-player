//! Which `whisper-server` to run. Several can exist on a Linux system, so the choice is explicit
//! and the first match wins:
//!
//! 1. `LANTERNA_WHISPER_SERVER`: a program named by the environment (tests, packagers);
//! 2. `whisper-server` beside the executable: what the Flatpak ships (built for the processor
//!    only, so it never uses the graphics card);
//! 3. the engine downloaded earlier into the models folder;
//! 4. `whisper-server` on `PATH` (a distribution package; it may use the graphics card);
//! 5. otherwise the engine can be downloaded, except inside the Flatpak, which must not fetch
//!    programs (and has one beside the executable anyway).

use std::ffi::OsStr;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use lanterna_core::speech::catalog::{self, Component};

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
        return Resolution::Found(Engine {
            exe: component.main_file(src.models),
            gpu: true,
        });
    }
    let on_path = src.path_var.and_then(|v| {
        std::env::split_paths(v)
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

/// [`resolve`] for this process and the models folder `models`.
pub fn resolve_here(models: &Path) -> Resolution {
    resolve_program_here(models, WHISPER, ENV_SERVER, catalog::whisper_runtime())
}

/// The same search for `llama-server`, the engine of the local translation. The Flatpak ships none
/// and never downloads one, so there the translation runs on a service the user sets up.
pub fn resolve_llama_here(models: &Path) -> Resolution {
    resolve_program_here(models, LLAMA, ENV_LLAMA, catalog::llama_runtime())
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
mod tests {
    use super::*;
    use std::ffi::OsString;

    fn program(dir: &Path, name: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, b"#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// A component that is "pinned" enough for the tests; only its folder and marker matter.
    const COMPONENT: Component = catalog::WHISPER_RUNTIME_LINUX_AARCH64;

    fn sources<'a>(models: &'a Path, path_var: &'a OsString) -> Sources<'a> {
        Sources {
            program: WHISPER,
            env_name: ENV_SERVER,
            env_server: None,
            exe_dir: None,
            path_var: Some(path_var.as_os_str()),
            models,
            flatpak: false,
            component: Some(&COMPONENT),
        }
    }

    #[test]
    fn the_first_match_wins_in_the_documented_order() {
        let dir = tempfile::tempdir().unwrap();
        let (env_dir, beside, models, path_dir) = (
            dir.path().join("env"),
            dir.path().join("beside"),
            dir.path().join("models"),
            dir.path().join("path"),
        );
        for d in [&env_dir, &beside, &path_dir] {
            std::fs::create_dir_all(d).unwrap();
        }
        let env_exe = program(&env_dir, "custom-server");
        let beside_exe = program(&beside, WHISPER);
        std::fs::create_dir_all(COMPONENT.install_dir(&models)).unwrap();
        let installed = COMPONENT.main_file(&models);
        std::fs::write(&installed, b"x").unwrap();
        let path_exe = program(&path_dir, WHISPER);
        let path_var = std::env::join_paths([&path_dir]).unwrap();

        let mut src = sources(&models, &path_var);
        src.env_server = Some(env_exe.as_os_str());
        src.exe_dir = Some(&beside);
        assert_eq!(
            resolve(&src),
            Resolution::Found(Engine {
                exe: env_exe.clone(),
                gpu: true
            })
        );
        src.env_server = None;
        assert_eq!(
            resolve(&src),
            Resolution::Found(Engine {
                exe: beside_exe,
                gpu: true
            }),
            "the Flatpak build has the Vulkan backend: the graphics card probe decides"
        );
        src.exe_dir = None;
        src.flatpak = true;
        assert_eq!(
            resolve(&src),
            Resolution::Found(Engine {
                exe: path_exe.clone(),
                gpu: true
            }),
            "inside the Flatpak nothing from the data folder runs"
        );
        src.flatpak = false;
        assert_eq!(
            resolve(&src),
            Resolution::Found(Engine {
                exe: installed.clone(),
                gpu: true
            })
        );
        std::fs::remove_file(&installed).unwrap();
        assert_eq!(
            resolve(&src),
            Resolution::Found(Engine {
                exe: path_exe,
                gpu: true
            })
        );
    }

    #[test]
    fn a_missing_or_unusable_program_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let path_var = std::env::join_paths([dir.path().join("none")]).unwrap();
        let models = dir.path().join("models");
        // The variable names a file that is not executable, and a folder has no server.
        let plain = dir.path().join("plain");
        std::fs::write(&plain, b"x").unwrap();
        let mut src = sources(&models, &path_var);
        src.env_server = Some(plain.as_os_str());
        src.exe_dir = Some(dir.path());
        assert_eq!(resolve(&src), Resolution::Download(&COMPONENT));
        src.env_server = Some(OsStr::new(""));
        assert_eq!(
            resolve(&src),
            Resolution::Download(&COMPONENT),
            "an empty variable is no variable"
        );
    }

    #[test]
    fn the_download_is_offered_only_outside_the_flatpak_and_where_there_is_an_engine() {
        let dir = tempfile::tempdir().unwrap();
        let path_var = OsString::new();
        let mut src = sources(dir.path(), &path_var);
        assert_eq!(resolve(&src), Resolution::Download(&COMPONENT));
        src.flatpak = true;
        assert_eq!(resolve(&src), Resolution::Unavailable);
        src.flatpak = false;
        src.component = None;
        assert_eq!(resolve(&src), Resolution::Unavailable);
    }

    #[test]
    fn the_engine_component_is_an_archive_whose_marker_is_the_program() {
        if let Some(component) = catalog::whisper_runtime() {
            assert!(component.zip && component.marker == Some(WHISPER));
        }
    }

    #[test]
    fn the_translation_engine_is_searched_by_its_own_name_and_variable() {
        let dir = tempfile::tempdir().unwrap();
        let (path_dir, models) = (dir.path().join("path"), dir.path().join("models"));
        std::fs::create_dir_all(&path_dir).unwrap();
        // A whisper-server on the PATH is not a llama-server.
        program(&path_dir, WHISPER);
        let path_var = std::env::join_paths([&path_dir]).unwrap();
        const LLAMA_COMPONENT: Component = catalog::LLAMA_SERVER_LINUX_AARCH64;
        let mut src = Sources {
            program: LLAMA,
            env_name: ENV_LLAMA,
            env_server: None,
            exe_dir: None,
            path_var: Some(path_var.as_os_str()),
            models: &models,
            flatpak: false,
            component: Some(&LLAMA_COMPONENT),
        };
        assert_eq!(resolve(&src), Resolution::Download(&LLAMA_COMPONENT));
        let llama = program(&path_dir, LLAMA);
        assert_eq!(
            resolve(&src),
            Resolution::Found(Engine {
                exe: llama,
                gpu: true
            })
        );
        // The Flatpak has none beside the program and never downloads one.
        let empty = OsString::new();
        src.path_var = Some(empty.as_os_str());
        src.flatpak = true;
        assert_eq!(resolve(&src), Resolution::Unavailable);
        assert_eq!(ENV_LLAMA, "LANTERNA_LLAMA_SERVER");
    }
}
