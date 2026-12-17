use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use lanterna_setup::registry::{self, Entry, PRODUCT_KEY, UNINSTALL_KEY, Value};
use lanterna_setup::{Engine, InstallOptions, Paths, Registry, UninstallOptions, payload, random_id};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READ};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{IShellLinkW, SLGP_RAWPATH, ShellLink};
use windows::core::{GUID, Interface, PCWSTR};

const FIXTURE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/fixture.payload"));
const MKV: &str = r"Software\Classes\.mkv";
const OPEN_WITH: &str = r"Software\Classes\.mkv\OpenWithProgids";
const USER_CHOICE: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.mkv\UserChoice";

struct Sandbox {
    root: PathBuf,
    registry: Registry,
}

impl Sandbox {
    fn new() -> Self {
        let id = random_id().unwrap();
        let root = std::env::temp_dir().join(format!("LanternaSetupTest-{id}"));
        fs::create_dir(&root).unwrap();
        Self { root, registry: Registry::sandbox(&id).unwrap() }
    }

    fn set(&self, key: &str, name: &str, value: Value) {
        self.registry.set(&Entry { key: key.into(), name: name.into(), value }).unwrap();
    }
}

fn sandbox_paths(root: &Path) -> Paths {
    let roaming = root.join("roaming").join("Lanterna");
    Paths {
        install_dir: root.join("Programs").join("Lanterna"),
        start_menu_dir: root.join("start-menu"),
        desktop_dir: root.join("desktop"),
        settings_dir: roaming.clone(),
        roaming_data_dir: roaming,
        local_data_dir: root.join("local").join("Lanterna"),
        temp_dir: root.join("temp"),
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let registry = self.registry.clear_sandbox();
        let files = fs::remove_dir_all(&self.root);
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
        fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3), pid: 5,
    };
    // This apartment handles only an explicitly named shortcut in the test sandbox.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            let persist: IPersistFile = link.cast().unwrap();
            persist.Load(PCWSTR(path.as_ptr()), STGM_READ).unwrap();
            let mut target = [0; 1024];
            let mut working = [0; 1024];
            link.GetPath(&mut target, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32).unwrap();
            link.GetWorkingDirectory(&mut working).unwrap();
            let decode = |buffer: &[u16]| String::from_utf16(buffer.split(|unit| *unit == 0).next().unwrap()).unwrap();
            assert_eq!(Path::new(&decode(&target)), install_dir.join("lanterna.exe"));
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
    let paths = sandbox_paths(&sandbox.root);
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
        desktop_shortcut: true, auto_update: false, language: "es".into(), ..InstallOptions::default()
    };
    let manifest = engine.install(FIXTURE, &options).unwrap();
    for entry in &manifest.files {
        assert_eq!(fs::metadata(paths.install_dir.join(&entry.path)).unwrap().len(), entry.size);
    }
    for entry in registry::install_plan(&paths.install_dir, &options, "0.0.0", manifest.size_kib()) {
        assert_eq!(sandbox.registry.get(&entry.key, &entry.name).unwrap(), Some(entry.value));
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
    assert_eq!(fs::read_dir(paths.install_dir.parent().unwrap()).unwrap().count(), 1);
    let choices = engine.silent_options(Some("it")).unwrap();
    assert_eq!(choices.install, options);
    assert_eq!(choices.association_language, "de");

    // The version text is outside the XZ stream. Reuse the same files for a newer release.
    let mut upgrade = FIXTURE.to_vec();
    let version = upgrade.windows(5).position(|bytes| bytes == b"0.0.0").unwrap();
    upgrade[version..version + 5].copy_from_slice(b"0.1.0");
    engine.install_silent(&upgrade, None).unwrap();
    assert!(!stale.exists());
    assert_eq!(sandbox.registry.get(PRODUCT_KEY, "AutoUpdate").unwrap(), Some(Value::Dword(0)));
    assert_eq!(sandbox.registry.get(PRODUCT_KEY, "Language").unwrap(), Some(Value::String("es".into())));
    assert_eq!(sandbox.registry.get(UNINSTALL_KEY, "DisplayVersion").unwrap(), Some(Value::String("0.1.0".into())));
    check_shortcut(&paths.desktop_dir.join("Lanterna.lnk"), &paths.install_dir);
    assert_eq!(fs::read(paths.settings_dir.join("settings.toml")).unwrap(), settings);
    assert_eq!(sandbox.registry.get(USER_CHOICE, "ProgId").unwrap(), Some(canary.clone()));

    engine.uninstall(UninstallOptions::default()).unwrap();
    assert!(!paths.install_dir.exists());
    assert!(!paths.start_menu_dir.join("Lanterna.lnk").exists());
    assert!(!paths.desktop_dir.join("Lanterna.lnk").exists());
    for action in registry::uninstall_plan() {
        match action {
            registry::Removal::Tree(key) => assert!(!sandbox.registry.key_exists(&key).unwrap()),
            registry::Removal::Value(key, name) => assert_eq!(sandbox.registry.get(&key, &name).unwrap(), None),
            registry::Removal::EmptyKey(_) => {}
        }
    }
    assert!(sandbox.registry.key_exists(MKV).unwrap());
    assert_eq!(sandbox.registry.get(MKV, "").unwrap(), Some(canary.clone()));
    assert_eq!(sandbox.registry.get(OPEN_WITH, "Other.Player").unwrap(), Some(canary.clone()));
    assert_eq!(sandbox.registry.get(USER_CHOICE, "ProgId").unwrap(), Some(canary.clone()));
    assert_eq!(sandbox.registry.get(PRODUCT_KEY, "OtherValue").unwrap(), Some(canary));
    for dir in [&paths.roaming_data_dir, &paths.local_data_dir] {
        assert_eq!(fs::read(dir.join("canary")).unwrap(), b"user data");
    }

    engine.install_silent(FIXTURE, Some("fr")).unwrap();
    assert!(!paths.desktop_dir.join("Lanterna.lnk").exists());
    sandbox.registry.remove(&registry::Removal::Value(PRODUCT_KEY.into(), "OtherValue".into())).unwrap();
    engine.uninstall(UninstallOptions { remove_user_data: true }).unwrap();
    assert!(!sandbox.registry.key_exists(PRODUCT_KEY).unwrap());
    assert!(!paths.roaming_data_dir.exists() && !paths.local_data_dir.exists());
}

#[test]
fn running_uninstaller_reaps_its_image() {
    // The copied test executable invokes the exact same self-removal path as the binary.
    if std::env::current_exe().unwrap().file_name().unwrap() == "lanterna-uninstall.exe" {
        let exe = std::env::current_exe().unwrap();
        let root = exe.ancestors().nth(3).unwrap();
        let id = root.file_name().unwrap().to_str().unwrap().strip_prefix("LanternaSetupTest-").unwrap();
        assert_eq!(id.len(), 32);
        assert!(id.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_eq!(root.parent().unwrap().canonicalize().unwrap(), std::env::temp_dir().canonicalize().unwrap());
        let registry = Registry::sandbox(id).unwrap();
        Engine::new(sandbox_paths(root), registry).unwrap()
            .uninstall_running(UninstallOptions::default()).unwrap();
        return;
    }
    let sandbox = Sandbox::new();
    let paths = sandbox_paths(&sandbox.root);
    let engine = Engine::new(paths.clone(), sandbox.registry.clone()).unwrap();
    engine.install(FIXTURE, &InstallOptions::default()).unwrap();
    let exe = paths.install_dir.join("lanterna-uninstall.exe");
    fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
    let child = Command::new(exe).args(["--exact", "running_uninstaller_reaps_its_image"])
        .output().unwrap();
    assert!(child.status.success(), "{}", String::from_utf8_lossy(&child.stdout));
    assert!(!paths.install_dir.exists());
    assert!(!sandbox.registry.key_exists(UNINSTALL_KEY).unwrap());
    let parent = paths.install_dir.parent().unwrap();
    let deadline = Instant::now() + Duration::from_secs(12);
    while fs::read_dir(parent).unwrap().next().is_some() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(fs::read_dir(parent).unwrap().next().is_none());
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
        println!("{} files, {} packed bytes, {} extracted bytes, {:.3} s",
            manifest.files.len(), data.len(),
            manifest.files.iter().map(|file| file.size).sum::<u64>(),
            start.elapsed().as_secs_f64());
    }
}
