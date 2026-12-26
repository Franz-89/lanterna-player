use super::*;

#[test]
fn this_computer_has_some_memory_and_some_of_it_is_free() {
    let memory = Memory::now().expect("the system says its memory");
    assert!(memory.free > 0 && memory.free <= memory.total, "{memory:?}");
    assert!(memory.total > 256 * 1024 * 1024, "{memory:?}");
    assert_eq!(physical(), Some(memory.total));
}

#[test]
fn the_available_memory_is_read_in_bytes() {
    let meminfo = "MemTotal:  16000 kB\nMemFree:  1000 kB\nMemAvailable:    5000 kB\n";
    assert_eq!(available(meminfo), Some(5000 * 1024));
    assert_eq!(available("MemTotal: 1 kB\n"), None);
}
