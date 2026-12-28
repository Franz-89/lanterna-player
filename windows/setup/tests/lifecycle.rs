use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use lanterna_setup::registry::{self, Entry, PRODUCT_KEY, UNINSTALL_KEY, Value};
use lanterna_setup::{
    Engine, Environment, InstallOptions, Paths, Progress, Registry, UninstallOptions, cli, payload,
    random_id, run_silent_install,
};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READ,
};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{IShellLinkW, SLGP_RAWPATH, ShellLink};
use windows::core::{GUID, Interface, PCWSTR};

const FIXTURE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/fixture.payload"));
const MKV: &str = r"Software\Classes\.mkv";
const OPEN_WITH: &str = r"Software\Classes\.mkv\OpenWithProgids";
const USER_CHOICE: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.mkv\UserChoice";

struct Sandbox {
    root: PathBuf,
    registry: Registry,
}

impl Sandbox {
    fn new() -> Self {
        let id = random_id().unwrap();
        let root = std::env::temp_dir().join(format!("LanternaSetupTest-{id}"));
        fs::create_dir(&root).unwrap();
        Self {
            root,
            registry: Registry::sandbox(&id).unwrap(),
        }
    }

    fn set(&self, key: &str, name: &str, value: Value) {
        self.registry
            .set(&Entry {
                key: key.into(),
                name: name.into(),
                value,
            })
            .unwrap();
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let registry = self.registry.clear_sandbox();
        // Setup leaves the install folder by moving the whole process into the sandbox, and tests run
        // in parallel in one process: step out again, and retry if another test moved in meanwhile.
        let mut files = Ok(());
        for _ in 0..100 {
            let _ = std::env::set_current_dir(std::env::temp_dir());
            files = fs::remove_dir_all(&self.root);
            if files.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        if !std::thread::panicking() {
            registry.unwrap();
            files.unwrap();
        }
    }
}

fn check_shortcut(file: &Path, install_dir: &Path) {
    use std::os::windows::ffi::OsStrExt;
    let path: Vec<_> = file.as_os_str().encode_wide().chain([0]).collect();
    let property = PROPERTYKEY {
        fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
        pid: 5,
    };
    // This apartment handles only an explicitly named shortcut in the test sandbox.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            let persist: IPersistFile = link.cast().unwrap();
            persist.Load(PCWSTR(path.as_ptr()), STGM_READ).unwrap();
            let mut target = [0; 1024];
            let mut working = [0; 1024];
            link.GetPath(&mut target, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)
                .unwrap();
            link.GetWorkingDirectory(&mut working).unwrap();
            let decode = |buffer: &[u16]| {
                String::from_utf16(buffer.split(|unit| *unit == 0).next().unwrap()).unwrap()
            };
            assert_eq!(
                Path::new(&decode(&target)),
                install_dir.join("lanterna.exe")
            );
            assert_eq!(Path::new(&decode(&working)), install_dir);

            let store: IPropertyStore = link.cast().unwrap();
            let mut variant = store.GetValue(&property).unwrap();
            let value = PropVariantToStringAlloc(&variant).unwrap();
            assert_eq!(value.to_string().unwrap(), "Lanterna.Player");
            CoTaskMemFree(Some(value.0.cast()));
            PropVariantClear(&mut variant).unwrap();
        }
        CoUninitialize();
    }
}

#[test]
fn install_upgrade_uninstall() {
    let sandbox = Sandbox::new();
    let paths = Paths::sandbox(&sandbox.root);
    let engine = Engine::new(paths.clone(), sandbox.registry.clone()).unwrap();
    let canary = Value::String("other-player".into());
    sandbox.set(MKV, "", canary.clone());
    sandbox.set(OPEN_WITH, "Other.Player", canary.clone());
    sandbox.set(USER_CHOICE, "ProgId", canary.clone());
    sandbox.set(PRODUCT_KEY, "OtherValue", canary.clone());
    for dir in [&paths.roaming_data_dir, &paths.local_data_dir] {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join("canary"), "user data").unwrap();
    }

    let options = InstallOptions {
        desktop_shortcut: true,
        auto_update: false,
        language: "es".into(),
        ..InstallOptions::default()
    };
    let manifest = engine.install(FIXTURE, &options).unwrap();
    for entry in &manifest.files {
        assert_eq!(
            fs::metadata(paths.install_dir.join(&entry.path))
                .unwrap()
                .len(),
            entry.size
        );
    }
    for entry in registry::install_plan(&paths.install_dir, &options, "0.0.0", manifest.size_kib())
    {
        assert_eq!(
            sandbox.registry.get(&entry.key, &entry.name).unwrap(),
            Some(entry.value)
        );
    }
    for dir in [&paths.start_menu_dir, &paths.desktop_dir] {
        check_shortcut(&dir.join("Lanterna.lnk"), &paths.install_dir);
    }

    let settings = b"ui_language = 'de'\n";
    fs::write(paths.settings_dir.join("settings.toml"), settings).unwrap();
    let stale = paths.install_dir.join("stale.dll");
    fs::write(&stale, "old install").unwrap();
    let mut broken = FIXTURE.to_vec();
    broken[0] = 0;
    assert!(engine.install_silent(&broken, None).is_err());
    assert!(stale.is_file());
    assert_eq!(
        fs::read_dir(paths.install_dir.parent().unwrap())
            .unwrap()
            .count(),
        1
    );
    let choices = engine.silent_options(Some("it")).unwrap();
    assert_eq!(choices.install.language, "es");
    assert!(choices.install.desktop_shortcut && !choices.install.auto_update);
    assert_eq!(choices.association_language, "de");

    // The version text is outside the XZ stream. Reuse the same files for a newer release.
    let mut upgrade = FIXTURE.to_vec();
    let version = upgrade
        .windows(5)
        .position(|bytes| bytes == b"0.0.0")
        .unwrap();
    upgrade[version..version + 5].copy_from_slice(b"0.1.0");
    engine.install_silent(&upgrade, None).unwrap();
    // An unrelated file makes the folder shared, so it is kept, not wiped.
    assert!(stale.is_file());
    fs::remove_file(&stale).unwrap();
    assert_eq!(
        sandbox.registry.get(PRODUCT_KEY, "AutoUpdate").unwrap(),
        Some(Value::Dword(0))
    );
    assert_eq!(
        sandbox.registry.get(PRODUCT_KEY, "Language").unwrap(),
        Some(Value::String("es".into()))
    );
    assert_eq!(
        sandbox
            .registry
            .get(UNINSTALL_KEY, "DisplayVersion")
            .unwrap(),
        Some(Value::String("0.1.0".into()))
    );
    check_shortcut(&paths.desktop_dir.join("Lanterna.lnk"), &paths.install_dir);
    assert_eq!(
        fs::read(paths.settings_dir.join("settings.toml")).unwrap(),
        settings
    );
    assert_eq!(
        sandbox.registry.get(USER_CHOICE, "ProgId").unwrap(),
        Some(canary.clone())
    );

    engine.uninstall(UninstallOptions::default()).unwrap();
    assert!(!paths.install_dir.exists());
    assert!(!paths.start_menu_dir.join("Lanterna.lnk").exists());
    assert!(!paths.desktop_dir.join("Lanterna.lnk").exists());
    for action in registry::uninstall_plan() {
        match action {
            registry::Removal::Tree(key) => assert!(!sandbox.registry.key_exists(&key).unwrap()),
            registry::Removal::Value(key, name) => {
                assert_eq!(sandbox.registry.get(&key, &name).unwrap(), None)
            }
            registry::Removal::EmptyKey(_) => {}
        }
    }
    assert!(sandbox.registry.key_exists(MKV).unwrap());
    assert_eq!(sandbox.registry.get(MKV, "").unwrap(), Some(canary.clone()));
    assert_eq!(
        sandbox.registry.get(OPEN_WITH, "Other.Player").unwrap(),
        Some(canary.clone())
    );
    assert_eq!(
        sandbox.registry.get(USER_CHOICE, "ProgId").unwrap(),
        Some(canary.clone())
    );
    assert_eq!(
        sandbox.registry.get(PRODUCT_KEY, "OtherValue").unwrap(),
        Some(canary)
    );
    for dir in [&paths.roaming_data_dir, &paths.local_data_dir] {
        assert_eq!(fs::read(dir.join("canary")).unwrap(), b"user data");
    }

    engine.install_silent(FIXTURE, Some("fr")).unwrap();
    assert!(!paths.desktop_dir.join("Lanterna.lnk").exists());
    sandbox
        .registry
        .remove(&registry::Removal::Value(
            PRODUCT_KEY.into(),
            "OtherValue".into(),
        ))
        .unwrap();
    engine
        .uninstall(UninstallOptions {
            remove_user_data: true,
        })
        .unwrap();
    assert!(!sandbox.registry.key_exists(PRODUCT_KEY).unwrap());
    assert!(!paths.roaming_data_dir.exists() && !paths.local_data_dir.exists());
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn running_uninstaller_removes_everything_including_itself() {
    let root = std::env::temp_dir().join(format!("LanternaSetupTest-{}", random_id().unwrap()));
    let environment = Environment::test(&root).unwrap();
    let sandbox = Sandbox {
        root: environment.test_root.clone().unwrap(),
        registry: environment.registry.clone(),
    };
    let paths = environment.paths.clone();
    let engine = Engine::new(paths.clone(), sandbox.registry.clone()).unwrap();
    engine.install(FIXTURE, &InstallOptions::default()).unwrap();
    // The real binary, started from the install folder with the silent flag of the installed entry.
    let exe = paths.install_dir.join("lanterna-uninstall.exe");
    fs::copy(env!("CARGO_BIN_EXE_lanterna-uninstall"), &exe).unwrap();
    let status = Command::new(&exe)
        .arg("--test-root")
        .arg(&sandbox.root)
        .arg("/VERYSILENT")
        .current_dir(&paths.install_dir)
        .status()
        .unwrap();
    assert!(status.success());
    wait_until("the uninstall", || {
        !paths.install_dir.exists() && !sandbox.registry.key_exists(UNINSTALL_KEY).unwrap()
    });
    assert!(!paths.start_menu_dir.join("Lanterna.lnk").exists());
    // The copy that did the work may linger shortly. It must live under the test root.
    // engine.install above moved this test process into the sandbox temp folder: step out of it first.
    std::env::set_current_dir(std::env::temp_dir()).unwrap();
    wait_until("the copy to exit", || {
        fs::remove_dir_all(&paths.temp_dir).is_ok() || !paths.temp_dir.exists()
    });
}

fn shared_sandbox() -> (Sandbox, Paths, Engine) {
    let sandbox = Sandbox::new();
    let paths = Paths::sandbox(&sandbox.root);
    let engine = Engine::new(paths.clone(), sandbox.registry.clone()).unwrap();
    (sandbox, paths, engine)
}

#[test]
fn shared_folder_keeps_unrelated_files() {
    let (_sandbox, paths, engine) = shared_sandbox();
    fs::create_dir_all(paths.install_dir.join("tools")).unwrap();
    fs::write(paths.install_dir.join("keep.txt"), "mine").unwrap();
    fs::write(
        paths.install_dir.join("tools").join("other.exe"),
        "mine too",
    )
    .unwrap();
    engine.install(FIXTURE, &InstallOptions::default()).unwrap();
    assert!(paths.install_dir.join("lanterna.exe").is_file());
    assert!(paths.install_dir.join("install-manifest.json").is_file());
    engine.install_silent(FIXTURE, None).unwrap();
    assert_eq!(
        fs::read(paths.install_dir.join("keep.txt")).unwrap(),
        b"mine"
    );
    engine.uninstall(UninstallOptions::default()).unwrap();
    assert_eq!(
        fs::read(paths.install_dir.join("keep.txt")).unwrap(),
        b"mine"
    );
    assert_eq!(
        fs::read(paths.install_dir.join("tools").join("other.exe")).unwrap(),
        b"mine too"
    );
    assert!(!paths.install_dir.join("lanterna.exe").exists());
    assert!(!paths.install_dir.join("install-manifest.json").exists());
    assert!(!paths.install_dir.join("licenses").exists());
}

#[test]
fn inno_install_in_a_shared_folder_is_migrated_without_touching_others() {
    let (sandbox, paths, engine) = shared_sandbox();
    let dir = &paths.install_dir;
    fs::create_dir_all(dir.join("licenses")).unwrap();
    for file in [
        "lanterna.exe",
        "libmpv-2.dll",
        "unins000.exe",
        "unins000.dat",
        "THIRD-PARTY-NOTICES.txt",
        "licenses/README.txt",
    ] {
        fs::write(dir.join(file), "inno").unwrap();
    }
    fs::write(dir.join("portable-notes.txt"), "mine").unwrap();
    sandbox.set(
        registry::INNO_KEY,
        "InstallLocation",
        Value::String(dir.display().to_string()),
    );
    sandbox.set(
        registry::INNO_KEY,
        "UninstallString",
        Value::String(format!("\"{}\"", dir.join("unins000.exe").display())),
    );
    engine.install_silent(FIXTURE, None).unwrap();
    assert_eq!(fs::read(dir.join("portable-notes.txt")).unwrap(), b"mine");
    assert!(!dir.join("unins000.exe").exists() && !dir.join("unins000.dat").exists());
    assert_eq!(
        fs::read(dir.join("libmpv-2.dll")).unwrap(),
        b"fixture library"
    );
    assert_ne!(fs::read(dir.join("lanterna.exe")).unwrap(), b"inno");
    engine.uninstall(UninstallOptions::default()).unwrap();
    assert_eq!(fs::read(dir.join("portable-notes.txt")).unwrap(), b"mine");
    assert!(!dir.join("lanterna.exe").exists());
}

#[test]
fn install_reports_progress_in_order() {
    let (_sandbox, paths, engine) = shared_sandbox();
    let mut events = Vec::new();
    engine
        .install_with_progress(FIXTURE, &InstallOptions::default(), &mut |event| {
            events.push(event)
        })
        .unwrap();
    assert!(matches!(
        events.first(),
        Some(Progress::Extract { done: 0, .. })
    ));
    let extracts: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            Progress::Extract { done, total } => Some((*done, *total)),
            _ => None,
        })
        .collect();
    assert!(
        extracts
            .windows(2)
            .all(|pair| pair[0].0 <= pair[1].0 && pair[0].1 == pair[1].1)
    );
    let (done, total) = *extracts.last().unwrap();
    assert!(total > 0 && done == total);
    assert_eq!(events.last(), Some(&Progress::Finishing));
    assert_eq!(
        events
            .iter()
            .filter(|event| **event == Progress::Finishing)
            .count(),
        1
    );
    // Nothing runs from this folder, so no app is asked to close.
    assert!(!events.contains(&Progress::ClosingApp));

    let mut events = Vec::new();
    engine
        .uninstall_with_progress(UninstallOptions::default(), &mut |event| events.push(event))
        .unwrap();
    assert_eq!(events, [Progress::Finishing]);
    assert!(!paths.install_dir.exists());
}

#[test]
fn cancelling_before_the_swap_leaves_the_install_untouched() {
    let (_sandbox, paths, engine) = shared_sandbox();
    engine.install(FIXTURE, &InstallOptions::default()).unwrap();
    let before = fs::read(paths.install_dir.join("lanterna.exe")).unwrap();
    let mut upgrade = FIXTURE.to_vec();
    let version = upgrade
        .windows(5)
        .position(|bytes| bytes == b"0.0.0")
        .unwrap();
    upgrade[version..version + 5].copy_from_slice(b"0.1.0");
    let cancel = engine.cancel_handle();
    let result = engine.install_with_progress(&upgrade, &InstallOptions::default(), &mut |event| {
        if matches!(event, Progress::Extract { .. }) {
            assert!(cancel.request());
        }
    });
    assert_eq!(result.unwrap_err().kind(), std::io::ErrorKind::Interrupted);
    assert_eq!(
        fs::read(paths.install_dir.join("lanterna.exe")).unwrap(),
        before
    );
    assert_eq!(
        fs::read_dir(paths.install_dir.parent().unwrap())
            .unwrap()
            .count(),
        1
    );
    // The cancellation is used up, so the next attempt works.
    engine
        .install(&upgrade, &InstallOptions::default())
        .unwrap();
}

/// Starts a copy of a system console program as the installed `lanterna.exe`.
fn start_fake_app(install_dir: &Path) -> std::process::Child {
    let system = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let exe = install_dir.join("lanterna.exe");
    fs::copy(system.join("System32").join("ping.exe"), &exe).unwrap();
    Command::new(&exe)
        .args(["-n", "120", "127.0.0.1"])
        .current_dir(std::env::temp_dir())
        .stdout(Stdio::null())
        .spawn()
        .unwrap()
}

#[test]
fn a_program_that_does_not_close_stops_the_update_before_the_swap() {
    let (_sandbox, paths, engine) = shared_sandbox();
    let engine = engine.with_close_timeout(Duration::from_secs(3));
    engine.install(FIXTURE, &InstallOptions::default()).unwrap();
    let mut app = start_fake_app(&paths.install_dir);
    let marker = paths.install_dir.join("marker.txt");
    fs::write(&marker, "x").unwrap();
    let mut events = Vec::new();
    let result = engine.install_with_progress(FIXTURE, &InstallOptions::default(), &mut |event| {
        events.push(event)
    });
    let still_alive = app.try_wait().unwrap().is_none();
    app.kill().unwrap();
    app.wait().unwrap();
    let error = result.unwrap_err();
    assert!(error.to_string().contains("still running"), "{error}");
    assert!(still_alive, "the update must never force-kill a program");
    assert!(events.contains(&Progress::ClosingApp));
    assert!(!events.contains(&Progress::Finishing));
    // The old install is exactly as it was, and no leftovers remain.
    assert!(marker.is_file());
    assert_eq!(
        fs::read_dir(paths.install_dir.parent().unwrap())
            .unwrap()
            .count(),
        1
    );
}

fn seed_inno(sandbox: &Sandbox, paths: &Paths, trailing_slash: bool) {
    let dir = &paths.install_dir;
    fs::create_dir_all(dir.join("licenses")).unwrap();
    for file in [
        "lanterna.exe",
        "libmpv-2.dll",
        "unins000.exe",
        "unins000.dat",
        "THIRD-PARTY-NOTICES.txt",
        "licenses/README.txt",
    ] {
        fs::write(dir.join(file), "inno").unwrap();
    }
    let location = dir.display().to_string() + if trailing_slash { "\\" } else { "" };
    sandbox.set(
        registry::INNO_KEY,
        "InstallLocation",
        Value::String(location),
    );
    sandbox.set(
        registry::INNO_KEY,
        "DisplayName",
        Value::String("Lanterna".into()),
    );
    sandbox.set(
        registry::INNO_KEY,
        "UninstallString",
        Value::String(format!("\"{}\"", dir.join("unins000.exe").display())),
    );
}

#[test]
fn inno_migration_keeps_the_choices_and_leaves_one_uninstall_entry() {
    let (sandbox, paths, engine) = shared_sandbox();
    seed_inno(&sandbox, &paths, true);
    sandbox.set(PRODUCT_KEY, "AutoUpdate", Value::Dword(0));
    sandbox.set(PRODUCT_KEY, "Language", Value::String("it".into()));
    fs::create_dir_all(&paths.desktop_dir).unwrap();
    fs::write(paths.desktop_dir.join("Lanterna.lnk"), "old shortcut").unwrap();

    engine.install_silent(FIXTURE, Some("en")).unwrap();
    for file in ["unins000.exe", "unins000.dat"] {
        assert!(
            !paths.install_dir.join(file).exists(),
            "{file} must be gone"
        );
    }
    assert!(paths.install_dir.join("lanterna.exe").is_file());
    assert!(
        paths.install_dir.join("lanterna-uninstall.exe").is_file()
            || paths.install_dir.join("install-manifest.json").is_file()
    );
    assert!(!sandbox.registry.key_exists(registry::INNO_KEY).unwrap());
    assert!(sandbox.registry.key_exists(UNINSTALL_KEY).unwrap());
    assert_eq!(
        sandbox.registry.get(PRODUCT_KEY, "AutoUpdate").unwrap(),
        Some(Value::Dword(0))
    );
    assert_eq!(
        sandbox.registry.get(PRODUCT_KEY, "Language").unwrap(),
        Some(Value::String("it".into()))
    );
    check_shortcut(&paths.desktop_dir.join("Lanterna.lnk"), &paths.install_dir);
    check_shortcut(
        &paths.start_menu_dir.join("Lanterna.lnk"),
        &paths.install_dir,
    );
}

#[test]
fn inno_migration_without_a_desktop_shortcut_creates_none() {
    let (sandbox, paths, engine) = shared_sandbox();
    seed_inno(&sandbox, &paths, false);
    engine.install_silent(FIXTURE, None).unwrap();
    assert!(!paths.desktop_dir.join("Lanterna.lnk").exists());
    assert!(!sandbox.registry.key_exists(registry::INNO_KEY).unwrap());
    assert!(!paths.install_dir.join("unins000.exe").exists());
}

#[test]
fn an_inno_entry_for_another_folder_is_left_alone() {
    let (sandbox, paths, engine) = shared_sandbox();
    sandbox.set(
        registry::INNO_KEY,
        "InstallLocation",
        Value::String(sandbox.root.join("Elsewhere").display().to_string()),
    );
    engine.install_silent(FIXTURE, None).unwrap();
    assert!(sandbox.registry.key_exists(registry::INNO_KEY).unwrap());
    assert!(paths.install_dir.join("lanterna.exe").is_file());
}

#[test]
fn inno_silent_command_line_keeps_the_previous_choices() {
    let root = std::env::temp_dir().join(format!("LanternaSetupTest-{}", random_id().unwrap()));
    let environment = Environment::test(&root).unwrap();
    let sandbox = Sandbox {
        root: environment.test_root.clone().unwrap(),
        registry: environment.registry.clone(),
    };
    let paths = environment.paths.clone();
    let args = |list: &[&str]| {
        cli::parse(
            ["--test-root", sandbox.root.to_str().unwrap()]
                .into_iter()
                .chain(list.iter().copied())
                .map(std::ffi::OsString::from),
        )
        .unwrap()
    };
    let inno = ["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-"];

    // Fresh machine: no desktop shortcut, updates on.
    run_silent_install(&args(&inno), FIXTURE).unwrap();
    assert!(!paths.desktop_dir.join("Lanterna.lnk").exists());
    assert_eq!(
        sandbox.registry.get(PRODUCT_KEY, "AutoUpdate").unwrap(),
        Some(Value::Dword(1))
    );

    // The user turned updates off and chose a language: both survive, and no shortcut appears.
    sandbox.set(PRODUCT_KEY, "AutoUpdate", Value::Dword(0));
    sandbox.set(PRODUCT_KEY, "Language", Value::String("it".into()));
    run_silent_install(&args(&inno), FIXTURE).unwrap();
    assert_eq!(
        sandbox.registry.get(PRODUCT_KEY, "AutoUpdate").unwrap(),
        Some(Value::Dword(0))
    );
    assert_eq!(
        sandbox.registry.get(PRODUCT_KEY, "Language").unwrap(),
        Some(Value::String("it".into()))
    );
    assert!(!paths.desktop_dir.join("Lanterna.lnk").exists());

    // An existing desktop shortcut is kept.
    fs::create_dir_all(&paths.desktop_dir).unwrap();
    fs::write(paths.desktop_dir.join("Lanterna.lnk"), "old").unwrap();
    run_silent_install(&args(&inno), FIXTURE).unwrap();
    check_shortcut(&paths.desktop_dir.join("Lanterna.lnk"), &paths.install_dir);
    assert_eq!(
        sandbox.registry.get(PRODUCT_KEY, "AutoUpdate").unwrap(),
        Some(Value::Dword(0))
    );
    assert_eq!(
        sandbox.registry.get(PRODUCT_KEY, "Language").unwrap(),
        Some(Value::String("it".into()))
    );
}

#[test]
fn only_lanternas_own_inno_uninstaller_is_retired() {
    let (sandbox, paths, engine) = shared_sandbox();
    let dir = &paths.install_dir;
    seed_inno(&sandbox, &paths, false);
    // Another Inno app was installed here first: its uninstaller is unins000, Lanterna's is unins001.
    fs::remove_file(dir.join("unins000.exe")).unwrap();
    fs::remove_file(dir.join("unins000.dat")).unwrap();
    for file in [
        "unins000.exe",
        "unins000.dat",
        "unins001.exe",
        "unins001.dat",
    ] {
        fs::write(dir.join(file), "x").unwrap();
    }
    sandbox.set(
        registry::INNO_KEY,
        "UninstallString",
        Value::String(format!("\"{}\"", dir.join("unins001.exe").display())),
    );
    engine.install_silent(FIXTURE, None).unwrap();
    assert!(dir.join("unins000.exe").is_file() && dir.join("unins000.dat").is_file());
    assert!(!dir.join("unins001.exe").exists() && !dir.join("unins001.dat").exists());
    assert!(!sandbox.registry.key_exists(registry::INNO_KEY).unwrap());
    assert!(dir.join("lanterna.exe").is_file());
}

#[test]
fn an_inno_uninstall_string_outside_the_folder_leaves_the_entry_alone() {
    let (sandbox, paths, engine) = shared_sandbox();
    seed_inno(&sandbox, &paths, false);
    sandbox.set(
        registry::INNO_KEY,
        "UninstallString",
        Value::String(format!(
            "\"{}\"",
            sandbox
                .root
                .join("Elsewhere")
                .join("unins000.exe")
                .display()
        )),
    );
    engine.install_silent(FIXTURE, None).unwrap();
    assert!(sandbox.registry.key_exists(registry::INNO_KEY).unwrap());
    assert!(paths.install_dir.join("unins000.exe").is_file());
}

#[test]
fn progress_stops_before_the_swap() {
    let (_sandbox, paths, engine) = shared_sandbox();
    engine.install(FIXTURE, &InstallOptions::default()).unwrap();
    fs::write(paths.install_dir.join("lanterna.exe"), "old").unwrap();
    let mut events = Vec::new();
    engine
        .install_with_progress(FIXTURE, &InstallOptions::default(), &mut |event| {
            if event == Progress::Finishing {
                // The last event arrives while the old files are still in place.
                assert_eq!(
                    fs::read(paths.install_dir.join("lanterna.exe")).unwrap(),
                    b"old"
                );
            }
            events.push(event);
        })
        .unwrap();
    assert_eq!(events.last(), Some(&Progress::Finishing));
}

fn upgrade_fails_while_a_file_is_held(shared: bool) {
    let (sandbox, paths, engine) = shared_sandbox();
    engine.install(FIXTURE, &InstallOptions::default()).unwrap();
    if shared {
        fs::write(paths.install_dir.join("keep.txt"), "mine").unwrap();
    }
    fs::write(paths.install_dir.join("lanterna.exe"), "old").unwrap();
    let registered = sandbox
        .registry
        .get(UNINSTALL_KEY, "DisplayVersion")
        .unwrap();
    let mut held = None;
    // A relaunched Lanterna would hold its executable open from this moment on.
    let result = engine.install_with_progress(FIXTURE, &InstallOptions::default(), &mut |event| {
        if event == Progress::Finishing {
            use std::os::windows::fs::OpenOptionsExt;
            held = Some(
                fs::OpenOptions::new()
                    .read(true)
                    .share_mode(1)
                    .open(paths.install_dir.join("lanterna.exe"))
                    .unwrap(),
            );
        }
    });
    assert!(result.is_err(), "the swap must fail while a file is in use");
    drop(held);
    assert_eq!(
        fs::read(paths.install_dir.join("lanterna.exe")).unwrap(),
        b"old"
    );
    if shared {
        assert_eq!(
            fs::read(paths.install_dir.join("keep.txt")).unwrap(),
            b"mine"
        );
    }
    assert_eq!(
        sandbox
            .registry
            .get(UNINSTALL_KEY, "DisplayVersion")
            .unwrap(),
        registered
    );
    assert_eq!(
        fs::read_dir(paths.install_dir.parent().unwrap())
            .unwrap()
            .count(),
        1
    );
    // Once the file is free again the update goes through.
    engine.install(FIXTURE, &InstallOptions::default()).unwrap();
    assert_ne!(
        fs::read(paths.install_dir.join("lanterna.exe")).unwrap(),
        b"old"
    );
}

#[test]
fn a_file_held_during_the_swap_rolls_back_a_whole_folder() {
    upgrade_fails_while_a_file_is_held(false);
}

#[test]
fn a_file_held_during_the_swap_rolls_back_a_shared_folder() {
    upgrade_fails_while_a_file_is_held(true);
}

#[test]
fn a_junction_in_the_test_root_is_refused() {
    let root = std::env::temp_dir().join(format!("LanternaSetupTest-{}", random_id().unwrap()));
    let outside = std::env::temp_dir().join(format!(
        "LanternaSetupTest-outside-{}",
        random_id().unwrap()
    ));
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(outside.join("Lanterna")).unwrap();
    fs::write(outside.join("Lanterna").join("lanterna.exe"), "real").unwrap();
    let junction = root.join("Programs");
    let status = Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&junction)
        .arg(&outside)
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    let sandbox = Sandbox {
        root: root.clone(),
        registry: Registry::sandbox(&random_id().unwrap()).unwrap(),
    };
    let paths = Paths::sandbox(&root);
    let engine = Engine::new(paths, sandbox.registry.clone())
        .unwrap()
        .with_test_root(root.clone());
    assert!(engine.install(FIXTURE, &InstallOptions::default()).is_err());
    assert_eq!(
        fs::read(outside.join("Lanterna").join("lanterna.exe")).unwrap(),
        b"real"
    );
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
    assert_eq!(fs::read_dir(outside.join("Lanterna")).unwrap().count(), 1);
    assert!(engine.uninstall(UninstallOptions::default()).is_err());
    assert!(outside.join("Lanterna").join("lanterna.exe").is_file());
    // rmdir removes the junction itself, not the folder it points to.
    fs::remove_dir(&junction).unwrap();
    fs::remove_dir_all(&outside).unwrap();
}

#[test]
fn a_foreign_file_that_the_payload_would_overwrite_is_refused() {
    let (sandbox, paths, engine) = shared_sandbox();
    fs::create_dir_all(&paths.install_dir).unwrap();
    fs::write(paths.install_dir.join("lanterna.exe"), "someone else's").unwrap();
    fs::write(paths.install_dir.join("keep.txt"), "mine").unwrap();
    // lanterna.exe is recognised as a Lanterna file (portable copy), so it is replaced, keep.txt stays.
    engine.install(FIXTURE, &InstallOptions::default()).unwrap();
    assert_eq!(
        fs::read(paths.install_dir.join("keep.txt")).unwrap(),
        b"mine"
    );
    // A non-Lanterna folder holding a clashing file is refused untouched.
    let other = paths.install_dir.parent().unwrap().join("Other");
    fs::create_dir_all(&other).unwrap();
    fs::write(other.join("THIRD-PARTY-NOTICES.txt"), "not ours").unwrap();
    let mut other_paths = paths.clone();
    other_paths.install_dir = other.clone();
    let other_engine = Engine::new(other_paths, sandbox.registry.clone()).unwrap();
    assert!(
        other_engine
            .install(FIXTURE, &InstallOptions::default())
            .is_err()
    );
    assert_eq!(
        fs::read(other.join("THIRD-PARTY-NOTICES.txt")).unwrap(),
        b"not ours"
    );
    assert!(!other.join("lanterna.exe").exists());
}

#[test]
#[ignore = "requires LANTERNA_MEASURE_PAYLOAD and a release build"]
fn measure_payload() {
    let data = fs::read(std::env::var_os("LANTERNA_MEASURE_PAYLOAD").unwrap()).unwrap();
    let sandbox = Sandbox::new();
    for run in 1..=3 {
        let dest = sandbox.root.join(format!("extract-{run}"));
        fs::create_dir(&dest).unwrap();
        let start = Instant::now();
        let manifest = payload::extract(data.as_slice(), &dest).unwrap();
        println!(
            "{} files, {} packed bytes, {} extracted bytes, {:.3} s",
            manifest.files.len(),
            data.len(),
            manifest.files.iter().map(|file| file.size).sum::<u64>(),
            start.elapsed().as_secs_f64()
        );
    }
}

/// A leftover whose file is held open without delete sharing, like an antivirus scan would.
fn locked_leftover(paths: &Paths) -> (PathBuf, fs::File) {
    use std::os::windows::fs::OpenOptionsExt;
    let old = paths
        .install_dir
        .parent()
        .unwrap()
        .join(format!("Lanterna.old-{}", random_id().unwrap()));
    fs::create_dir_all(&old).unwrap();
    let file = old.join("install-manifest.json");
    fs::write(&file, "{}").unwrap();
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&file)
        .unwrap();
    (old, held)
}

#[test]
fn a_locked_leftover_never_fails_an_install_and_is_cleaned_later() {
    let (_sandbox, paths, engine) = shared_sandbox();
    let (old, held) = locked_leftover(&paths);
    engine.install_silent(FIXTURE, None).unwrap();
    assert!(old.exists(), "a locked leftover stays for the next run");
    drop(held);
    engine.install_silent(FIXTURE, None).unwrap();
    assert!(!old.exists(), "the next setup removes the leftover");
}

#[test]
fn a_locked_leftover_never_fails_an_uninstall() {
    let (_sandbox, paths, engine) = shared_sandbox();
    engine.install_silent(FIXTURE, None).unwrap();
    let (old, held) = locked_leftover(&paths);
    engine.uninstall(UninstallOptions::default()).unwrap();
    assert!(!paths.install_dir.join("lanterna.exe").exists());
    assert!(old.exists(), "still locked: left for later");
    drop(held);
    // A later setup (or uninstall) finishes the job.
    engine.uninstall(UninstallOptions::default()).unwrap();
    assert!(!old.exists());
}

#[test]
fn a_briefly_locked_leftover_is_removed_by_retrying() {
    let (_sandbox, paths, engine) = shared_sandbox();
    engine.install_silent(FIXTURE, None).unwrap();
    let (old, held) = locked_leftover(&paths);
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(500));
        drop(held);
    });
    engine.uninstall(UninstallOptions::default()).unwrap();
    release.join().unwrap();
    assert!(
        !old.exists(),
        "the leftover is retried while the lock is transient"
    );
}

#[test]
fn uninstalling_a_migrated_inno_install_removes_the_start_menu_shortcut() {
    let (sandbox, paths, engine) = shared_sandbox();
    seed_inno(&sandbox, &paths, true);
    fs::create_dir_all(&paths.start_menu_dir).unwrap();
    fs::create_dir_all(&paths.desktop_dir).unwrap();
    fs::write(
        paths.start_menu_dir.join("Lanterna.lnk"),
        "inno start menu shortcut",
    )
    .unwrap();
    fs::write(
        paths.desktop_dir.join("Lanterna.lnk"),
        "inno desktop shortcut",
    )
    .unwrap();
    engine.install_silent(FIXTURE, None).unwrap();
    check_shortcut(
        &paths.start_menu_dir.join("Lanterna.lnk"),
        &paths.install_dir,
    );
    engine.uninstall(UninstallOptions::default()).unwrap();
    assert!(
        !paths.start_menu_dir.join("Lanterna.lnk").exists(),
        "the Start menu shortcut must go"
    );
    assert!(
        !paths.desktop_dir.join("Lanterna.lnk").exists(),
        "the desktop shortcut must go"
    );
    let leftovers = fs::read_dir(paths.install_dir.parent().unwrap())
        .unwrap()
        .count();
    assert_eq!(leftovers, 0, "no .old/.failed folder may remain");
}

const CHILD_SANDBOX: &str = "LANTERNA_TEST_CHILD_SANDBOX";

/// Runs inside a child process whose working folder is the install folder. Does nothing otherwise.
#[test]
fn child_update_from_the_install_folder() {
    let Some(root) = std::env::var_os(CHILD_SANDBOX) else {
        return;
    };
    let root = PathBuf::from(root);
    let id = root
        .file_name()
        .unwrap()
        .to_string_lossy()
        .replacen("LanternaSetupTest-", "", 1);
    let engine = Engine::new(Paths::sandbox(&root), Registry::sandbox(&id).unwrap()).unwrap();
    engine.install_silent(FIXTURE, None).unwrap();
}

#[test]
fn an_update_started_from_the_install_folder_leaves_nothing_behind() {
    // The auto-updater starts the installer from a shortcut whose working folder is the install
    // folder. That folder is renamed during the swap, so a handle to it must not stay open. The
    // working folder is per process, hence the child process.
    let (sandbox, paths, engine) = shared_sandbox();
    engine.install_silent(FIXTURE, None).unwrap();
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "child_update_from_the_install_folder",
            "--exact",
            "--nocapture",
        ])
        .env(CHILD_SANDBOX, &sandbox.root)
        .current_dir(&paths.install_dir)
        .status()
        .unwrap();
    assert!(
        status.success(),
        "the update must succeed from inside the install folder"
    );
    let leftovers = fs::read_dir(paths.install_dir.parent().unwrap())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("Lanterna.old-")
        })
        .count();
    assert_eq!(
        leftovers, 0,
        "the previous folder must be removed by the same setup run"
    );
}

/// The fixture payload with its version text changed (the text is outside the compressed data).
fn fixture_version(version: &[u8; 5]) -> Vec<u8> {
    let mut payload = FIXTURE.to_vec();
    let at = payload
        .windows(5)
        .position(|bytes| bytes == b"0.0.0")
        .unwrap();
    payload[at..at + 5].copy_from_slice(version);
    payload
}

#[test]
fn an_older_setup_does_not_replace_a_newer_install_unless_allowed() {
    let (sandbox, paths, engine) = shared_sandbox();
    let newer = fixture_version(b"0.2.0");
    engine.install_silent(&newer, None).unwrap();
    let error = engine.install_silent(FIXTURE, None).unwrap_err();
    assert!(
        error
            .get_ref()
            .is_some_and(|inner| inner.is::<lanterna_setup::DowngradeRefused>()),
        "{error}"
    );
    // Nothing changed.
    assert_eq!(
        sandbox
            .registry
            .get(UNINSTALL_KEY, "DisplayVersion")
            .unwrap(),
        Some(Value::String("0.2.0".into()))
    );
    assert!(paths.install_dir.join("lanterna.exe").is_file());
    // The same version still reinstalls, and a newer one still upgrades.
    engine.install_silent(&newer, None).unwrap();
    engine
        .install_silent(&fixture_version(b"0.3.0"), None)
        .unwrap();
    // The explicit switch allows going back.
    let engine = Engine::new(paths.clone(), sandbox.registry.clone())
        .unwrap()
        .with_allow_downgrade(true);
    engine.install_silent(FIXTURE, None).unwrap();
    assert_eq!(
        sandbox
            .registry
            .get(UNINSTALL_KEY, "DisplayVersion")
            .unwrap(),
        Some(Value::String("0.0.0".into()))
    );
}

#[test]
fn upgrading_an_older_install_moves_the_360_extensions_to_their_progid() {
    let (sandbox, _paths, engine) = shared_sandbox();
    let insv = r"Software\Classes\.insv\OpenWithProgids";
    sandbox.set(insv, "Lanterna.VideoFile", Value::String(String::new()));
    sandbox.set(insv, "Foreign.Insv", Value::String(String::new()));
    engine.install_silent(FIXTURE, None).unwrap();
    let get = |name| sandbox.registry.get(insv, name).unwrap();
    assert!(get("Lanterna.VideoFile").is_none());
    assert!(get("Lanterna.Video360File").is_some());
    assert!(get("Foreign.Insv").is_some());
    engine.uninstall(UninstallOptions::default()).unwrap();
    assert!(get("Lanterna.Video360File").is_none());
    assert!(get("Foreign.Insv").is_some());
    assert!(
        !sandbox
            .registry
            .key_exists(r"Software\Classes\Lanterna.Video360File")
            .unwrap()
    );
}

#[test]
fn upgrading_an_older_install_gives_pictures_models_and_360_pictures_their_own_icons() {
    let (sandbox, paths, engine) = shared_sandbox();
    let exe = paths.install_dir.join("lanterna.exe").display().to_string();
    let old = Value::String(format!(r#""{exe}",0"#));
    for class in ["Lanterna.ImageFile", "Lanterna.ModelFile"] {
        sandbox.set(
            &format!(r"Software\Classes\{class}\DefaultIcon"),
            "",
            old.clone(),
        );
    }
    let insp = r"Software\Classes\.insp\OpenWithProgids";
    sandbox.set(insp, "Lanterna.ImageFile", Value::String(String::new()));
    sandbox.set(insp, "Foreign.Insp", Value::String(String::new()));
    engine.install_silent(FIXTURE, None).unwrap();
    let names = |name| sandbox.registry.get(insp, name).unwrap();
    assert!(names("Lanterna.ImageFile").is_none());
    assert!(names("Lanterna.Image360File").is_some());
    assert!(names("Foreign.Insp").is_some());
    let icon = |class: &str| {
        sandbox
            .registry
            .get(&format!(r"Software\Classes\{class}\DefaultIcon"), "")
            .unwrap()
    };
    assert_eq!(
        icon("Lanterna.Image360File"),
        Some(Value::String(format!(r#""{exe}",-7"#)))
    );
    assert_eq!(
        icon("Lanterna.ImageFile"),
        Some(Value::String(format!(r#""{exe}",-5"#)))
    );
    assert_eq!(
        icon("Lanterna.ModelFile"),
        Some(Value::String(format!(r#""{exe}",-6"#)))
    );
}

#[test]
fn uninstall_leaves_no_empty_extension_keys_behind() {
    let (sandbox, _paths, engine) = shared_sandbox();
    // `.mkv` belongs to another program and must stay; `.avi` did not exist before the install.
    sandbox.set(MKV, "", Value::String("Other.Player".into()));
    assert!(
        !sandbox
            .registry
            .key_exists(r"Software\Classes\.avi")
            .unwrap()
    );
    engine.install_silent(FIXTURE, None).unwrap();
    assert!(
        sandbox
            .registry
            .key_exists(r"Software\Classes\.avi\OpenWithProgids")
            .unwrap()
    );
    engine.uninstall(UninstallOptions::default()).unwrap();
    assert!(
        !sandbox
            .registry
            .key_exists(r"Software\Classes\.avi")
            .unwrap()
    );
    assert!(sandbox.registry.key_exists(MKV).unwrap());
}

#[test]
fn a_shortcut_staging_folder_left_by_a_killed_setup_is_removed_by_the_next_one() {
    let (_sandbox, paths, engine) = shared_sandbox();
    let stale = paths.start_menu_dir.join(".Lanterna.link-1234");
    fs::create_dir_all(&stale).unwrap();
    fs::write(stale.join("Lanterna.lnk"), b"x").unwrap();
    let other = paths.start_menu_dir.join("Keep this folder");
    fs::create_dir_all(&other).unwrap();
    engine.install_silent(FIXTURE, None).unwrap();
    assert!(!stale.exists());
    assert!(other.is_dir());
}

#[test]
fn a_silent_setup_leaves_a_running_command_alone() {
    let (_sandbox, paths, engine) = shared_sandbox();
    engine.install(FIXTURE, &InstallOptions::default()).unwrap();
    let mut command = start_fake_app(&paths.install_dir.join("bin"));
    let marker = paths.install_dir.join("marker.txt");
    fs::write(&marker, "x").unwrap();
    let mut events = Vec::new();
    let result = engine.install_with_progress(FIXTURE, &InstallOptions::default(), &mut |event| {
        events.push(event)
    });
    let still_alive = command.try_wait().unwrap().is_none();
    command.kill().unwrap();
    command.wait().unwrap();
    let error = result.unwrap_err();
    assert!(error.to_string().contains("command line"), "{error}");
    assert!(still_alive);
    assert!(!events.contains(&Progress::ClosingApp));
    assert!(marker.is_file());
}
