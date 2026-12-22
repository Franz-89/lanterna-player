use super::*;

#[test]
fn the_processor_facts_are_read() {
    let cpu = probe_cpu();
    assert!(cpu.logical >= 1 && cpu.ram_total > 0 && !cpu.name.is_empty());
    let free = available_ram();
    assert!(free > 0 && free <= cpu.ram_total);
}

#[test]
fn reading_the_hardware_never_panics_and_is_stable() {
    let first = read();
    if first.definitive {
        assert_eq!(first, read());
    }
    assert_eq!(first.hardware.cpu, probe_cpu());
}
