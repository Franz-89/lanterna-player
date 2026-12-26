use super::*;

#[cfg(windows)]
#[allow(unsafe_code)]
#[test]
fn a_child_and_a_thread_start_below_normal() {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Threading::{
        BELOW_NORMAL_PRIORITY_CLASS, GetCurrentThread, GetPriorityClass, GetThreadPriority,
        THREAD_PRIORITY_BELOW_NORMAL,
    };
    let ping = std::path::Path::new(&std::env::var_os("SystemRoot").unwrap())
        .join("System32")
        .join("PING.EXE");
    let mut cmd = Command::new(ping);
    cmd.args(["-n", "30", "127.0.0.1"])
        .stdout(std::process::Stdio::null());
    lower_child(&mut cmd);
    let mut child = cmd.spawn().unwrap();
    // SAFETY: the handle is the child's own, open until `child` is dropped.
    let class = unsafe { GetPriorityClass(HANDLE(child.as_raw_handle())) };
    let _ = child.kill();
    let _ = child.wait();
    assert_eq!(class, BELOW_NORMAL_PRIORITY_CLASS.0);
    std::thread::spawn(|| {
        lower_thread();
        // SAFETY: the pseudo handle of the calling thread needs no closing.
        let priority = unsafe { GetThreadPriority(GetCurrentThread()) };
        assert_eq!(priority, THREAD_PRIORITY_BELOW_NORMAL.0);
    })
    .join()
    .unwrap();
}

#[cfg(target_os = "linux")]
#[test]
fn a_child_and_a_thread_start_below_normal() {
    let mut cmd = Command::new("nice");
    lower_child(&mut cmd);
    let out = cmd.output().unwrap();
    let nice: i32 = String::from_utf8_lossy(&out.stdout).trim().parse().unwrap();
    assert!(nice >= 5, "{nice}");
    std::thread::spawn(|| {
        lower_thread();
        // The raw value of the calling thread.
        let thread = rustix::process::getpriority_process(None).unwrap();
        assert!(thread >= 5, "{thread}");
    })
    .join()
    .unwrap();
}
