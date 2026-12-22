use super::*;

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
    let hw = hardware();
    assert_eq!(hw, hardware());
    assert!(hw.cpu.logical >= 1);
    assert!(hw.cpu.ram_total > 0);
    assert_eq!(known(), Some(hw));
    assert!(available_ram() > 0);
}
