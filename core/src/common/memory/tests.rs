use super::*;

#[test]
fn this_computer_has_some_memory_and_some_of_it_is_free() {
    let memory = Memory::now().expect("the system says its memory");
    assert!(memory.free > 0 && memory.free <= memory.total, "{memory:?}");
    assert!(memory.total > 256 * 1024 * 1024, "{memory:?}");
}

#[test]
fn what_linux_and_macos_say_is_read() {
    let text = "MemTotal:       16384 kB\nMemFree:  1 kB\nMemAvailable:    8192 kB\n";
    assert_eq!(in_meminfo(text), Some(8192 * 1024));
    assert_eq!(in_meminfo("MemTotal: 1 kB\n"), None);
    let text = "Mach Virtual Memory Statistics: (page size of 16384 bytes)\n\
                Pages free:                               10.\n\
                Pages active:                            500.\n\
                Pages inactive:                           20.\n\
                Pages speculative:                         3.\n\
                Pages throttled:                           0.\n\
                Pages wired down:                         70.\n\
                Pages purgeable:                           4.\n\
                \"Translation faults\":                 12345.\n";
    assert_eq!(in_vm_stat(text), Some(37 * 16384));
    assert_eq!(in_vm_stat("page size of 16384 bytes)\n"), None);
}
