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

#[test]
fn an_empty_or_relative_path_entry_never_names_the_engine() {
    // A relative entry would run a program from whatever folder Lanterna was started in.
    let here = tempfile::tempdir_in(".").unwrap();
    program(here.path(), WHISPER);
    let relative = here.path().file_name().unwrap().to_owned();
    let models = tempfile::tempdir().unwrap();
    let path_var = std::env::join_paths([OsString::new(), relative, ".".into()]).unwrap();
    assert_eq!(
        resolve(&sources(models.path(), &path_var)),
        Resolution::Download(&COMPONENT)
    );
    let absolute = std::env::join_paths([here.path().canonicalize().unwrap()]).unwrap();
    assert!(matches!(
        resolve(&sources(models.path(), &absolute)),
        Resolution::Found(_)
    ));
}

#[test]
fn an_engine_of_the_models_folder_without_a_record_is_adopted_but_a_found_one_is_not() {
    let models = tempfile::tempdir().unwrap();
    let empty = OsString::new();
    let dir = COMPONENT.install_dir(models.path());
    std::fs::create_dir_all(&dir).unwrap();
    program(&dir, COMPONENT.marker.unwrap());
    let src = sources(models.path(), &empty);
    assert!(matches!(resolve(&src), Resolution::Found(_)));
    assert!(dir.join(Component::STAMP_FILE).is_file());
    // A program on the path leaves the models folder alone.
    let other = tempfile::tempdir().unwrap();
    let path_dir = tempfile::tempdir().unwrap();
    program(path_dir.path(), WHISPER);
    let path_var = std::env::join_paths([path_dir.path()]).unwrap();
    assert!(matches!(
        resolve(&sources(other.path(), &path_var)),
        Resolution::Download(_) | Resolution::Found(_)
    ));
    assert!(!COMPONENT.install_dir(other.path()).exists());
}
