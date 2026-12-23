use super::*;
use std::sync::atomic::{AtomicU32, Ordering};

static SEEN: AtomicU32 = AtomicU32::new(0);

#[test]
fn the_hook_gets_every_adopted_child() {
    let mut cmd = if cfg!(windows) {
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", "exit", "0"]);
        c
    } else {
        std::process::Command::new("true")
    };
    let mut child = cmd.stdin(std::process::Stdio::null()).spawn().unwrap();
    // Nothing registered yet: adopting does nothing.
    adopt(&child);
    set_child_hook(|c| SEEN.store(c.id(), Ordering::SeqCst));
    adopt(&child);
    assert_eq!(SEEN.load(Ordering::SeqCst), child.id());
    let _ = child.wait();
}
