use super::*;
use crate::speech::model_policy::{Capacity, CpuState, Gpu, Placement, Plan, choose_translation};
use crate::speech::run::Handle;
use crate::speech::{TranslationChoice, TranslationModel};

#[test]
fn meminfo_values_are_read_in_bytes() {
    let text = "MemTotal:       16384 kB\nMemFree:  1 kB\nMemAvailable:    8192 kB\n";
    assert_eq!(parse_meminfo(text, "MemTotal"), Some(16384 * 1024));
    assert_eq!(parse_meminfo(text, "MemAvailable"), Some(8192 * 1024));
    assert_eq!(parse_meminfo(text, "Swap"), None);
    assert_eq!(parse_meminfo("MemTotal: x kB", "MemTotal"), None);
}

#[test]
fn the_processor_name_comes_from_the_best_field_there_is() {
    let x86 = "processor : 0\nmodel name\t: AMD Ryzen 7 5800X 8-Core Processor\nflags : avx2\n";
    assert_eq!(parse_cpu_name(x86), "AMD Ryzen 7 5800X 8-Core Processor");
    let pi = "processor : 0\nHardware : BCM2711\nModel : Raspberry Pi 4\n";
    assert_eq!(parse_cpu_name(pi), "Raspberry Pi 4");
    let arm = "processor : 0\nCPU implementer : 0x61\nCPU part : 0x023\n";
    assert_eq!(parse_cpu_name(arm), "ARM 0x61 0x023");
    assert_eq!(parse_cpu_name(""), "Unknown processor");
}

#[test]
fn the_hardware_is_read_once_and_has_processor_facts() {
    let hw = hardware().hardware;
    assert_eq!(hw, hardware().hardware);
    assert!(hw.cpu.logical >= 1);
    assert!(hw.cpu.ram_total > 0);
    assert!(available_ram() > 0);
}

/// A long-running program stands in for the server.
#[test]
fn a_server_is_tied_to_lanterna_and_ends_with_its_slot() {
    let args = ["30".into()];
    let launch = ServerLaunch {
        exe: Path::new("/bin/sleep"),
        args: &args,
        envs: &[],
        log: None,
    };
    let handle = Handle::<TiedChild>::new();
    let server = start_server(&launch).unwrap();
    let pid = server.pid() as libc::pid_t;
    handle.slot.set(server);
    // SAFETY: signal 0 only checks that the process exists.
    let alive = || unsafe { libc::kill(pid, 0) == 0 };
    assert!(alive() && !handle.slot.exited());
    handle.slot.stop_and_wait();
    assert!(!alive());
    // The kernel ends it when the thread that started it is gone.
    let child = std::thread::spawn(move || {
        let mut child = start_tool(Command::new("/bin/sleep").arg("30")).unwrap();
        assert!(child.try_wait().unwrap().is_none());
        child
    });
    let status = child.join().unwrap().wait().unwrap();
    assert_eq!(status.code(), None, "ended by a signal");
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
