use super::*;
use crate::speech::model_policy::{Capacity, CpuState, Gpu, Placement, Plan, choose_translation};
use crate::speech::process::ManagedChild;
use crate::speech::run::Handle;
use crate::speech::{TranslationChoice, TranslationModel, catalog};
use std::ffi::OsString;
use std::process::Stdio;
use std::time::{Duration, Instant};

fn system(program: &str) -> PathBuf {
    std::env::var_os("SystemRoot")
        .map_or_else(|| "C:/Windows".into(), PathBuf::from)
        .join("System32")
        .join(program)
}

/// A program that stands in for the server and runs for about `secs` seconds.
fn ping(secs: u32) -> Command {
    let mut command = Command::new(system("PING.EXE"));
    command
        .args(["-n", &secs.to_string(), "127.0.0.1"])
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    command
}

/// When the job refuses the process it is killed, not left running outside it.
#[test]
fn a_process_the_job_refuses_is_killed() {
    let mut child = ping(30)
        .creation_flags(CREATE_NO_WINDOW.0 | CREATE_SUSPENDED.0)
        .spawn()
        .unwrap();
    assert!(join_job_and_resume(&mut child, HANDLE::default()).is_err());
    assert!(matches!(child.try_wait(), Ok(Some(_))), "the child is gone");
}

#[test]
fn killing_the_slot_ends_the_process_and_a_dead_one_is_noticed() {
    let slot = Handle::new().slot;
    slot.set(start_in_job(ping(30)).unwrap());
    assert!(slot.is_running() && !slot.exited());
    slot.kill();
    assert!(!slot.is_running());
    // A process that ends by itself is seen as exited.
    slot.set(start_in_job(ping(1)).unwrap());
    let deadline = Instant::now() + Duration::from_secs(10);
    while !slot.exited() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(slot.exited());
}

/// A stop that empties the slot must not return before the child has let go of its files.
#[test]
fn stopping_the_server_returns_only_when_it_released_its_file() {
    use std::os::windows::fs::OpenOptionsExt;

    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("model.gguf");
    let held = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .share_mode(0)
        .open(&model)
        .unwrap();
    let mut command = ping(30);
    command.stdout(Stdio::from(held));
    let slot = Handle::new().slot;
    slot.set(start_in_job(command).unwrap());
    assert!(
        std::fs::remove_file(&model).is_err(),
        "the child holds the file"
    );
    slot.stop_and_wait();
    assert!(
        std::fs::remove_file(&model).is_ok(),
        "the slot is empty and the child is gone"
    );
}

#[test]
fn a_started_server_sees_the_given_environment() {
    let dir = tempfile::tempdir().unwrap();
    let (exe, log) = (system("cmd.exe"), dir.path().join("server.log"));
    let args: [OsString; 2] = ["/C".into(), "set".into()];
    let envs: [(OsString, Option<OsString>); 2] = [
        ("GGML_VK_VISIBLE_DEVICES".into(), Some("1".into())),
        ("PATHEXT".into(), None),
    ];
    let launch = ServerLaunch {
        exe: Path::new(&exe),
        args: &args,
        envs: &envs,
        log: Some(&log),
    };
    let mut server = start_in_job(launch.command()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !server.exited() {
        assert!(Instant::now() < deadline, "cmd.exe did not finish in time");
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(server);
    let output = std::fs::read_to_string(&log).unwrap();
    let value = |name: &str| {
        output.lines().find_map(|line| {
            let (key, value) = line.split_once('=')?;
            key.eq_ignore_ascii_case(name).then(|| value.trim_end())
        })
    };
    assert_eq!(value("GGML_VK_VISIBLE_DEVICES"), Some("1"));
    assert_ne!(value("SystemRoot"), None, "the rest is inherited");
}

#[test]
fn the_processor_facts_are_read() {
    let cpu = probe_cpu();
    assert!(cpu.logical >= 1 && cpu.ram_total > 0 && !cpu.name.is_empty());
    let free = available_ram();
    assert!(free > 0 && free <= cpu.ram_total);
}

#[test]
fn reading_the_hardware_never_panics_and_is_stable() {
    let first = hardware();
    if first.definitive {
        assert_eq!(first, hardware());
    }
    assert_eq!(first.hardware.cpu, probe_cpu());
}

#[test]
fn the_llama_licence_is_written_unless_the_archive_has_one() {
    assert!(LLAMA_CPP_LICENCE.starts_with("MIT License"));
    let dir = tempfile::tempdir().unwrap();
    let licence = dir.path().join("LICENSE");
    unpacked(&catalog::WHISPER_RUNTIME, dir.path());
    assert!(!licence.exists(), "only llama.cpp's archive lacks it");
    unpacked(&catalog::LLAMA_SERVER, dir.path());
    assert_eq!(
        std::fs::read_to_string(&licence).unwrap(),
        LLAMA_CPP_LICENCE
    );
    std::fs::write(&licence, "own").unwrap();
    unpacked(&catalog::LLAMA_SERVER, dir.path());
    assert_eq!(std::fs::read_to_string(&licence).unwrap(), "own");
}

#[test]
fn a_zip_is_unpacked_and_a_broken_one_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let (source, out) = (dir.path().join("in"), dir.path().join("out"));
    std::fs::create_dir_all(&source).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(source.join("whisper.dll"), b"dll").unwrap();
    let zip = dir.path().join("pack.zip");
    let packed = tar()
        .args(["-a", "-c", "-f"])
        .arg(&zip)
        .arg("-C")
        .arg(&source)
        .arg("whisper.dll")
        .status()
        .unwrap();
    assert!(packed.success());
    unpack(&zip, &out).unwrap();
    assert_eq!(std::fs::read(out.join("whisper.dll")).unwrap(), b"dll");
    std::fs::write(&zip, b"this is not a zip").unwrap();
    assert!(unpack(&zip, &out).is_err());
}

/// This system lets the light translation model run on the processor; the accurate one always needs a card.
#[test]
fn the_translation_falls_back_to_the_processor() {
    let policy = TRANSLATION_POLICY;
    let no_card = |cpu| Capacity {
        gpu: Gpu::None,
        vram: 0,
        cpu,
    };
    for choice in [TranslationChoice::Auto, TranslationChoice::Accurate] {
        assert_eq!(
            choose_translation(choice, &no_card(CpuState::Passed), policy),
            Some(Plan {
                model: TranslationModel::Light,
                placement: Placement::Cpu
            })
        );
    }
    let slow = no_card(CpuState::TooSlow);
    assert_eq!(
        choose_translation(TranslationChoice::Auto, &slow, policy),
        None
    );
}
