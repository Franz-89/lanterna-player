use super::*;
use std::sync::atomic::{AtomicU32, Ordering};

static SEEN: AtomicU32 = AtomicU32::new(0);

#[test]
fn the_hook_gets_every_adopted_child() {
    let mut child = std::process::Command::new(if cfg!(windows) { "cmd" } else { "true" })
        .spawn()
        .unwrap();
    // Nothing registered yet: adopting does nothing.
    adopt(&child);
    set_child_hook(|c| SEEN.store(c.id(), Ordering::SeqCst));
    adopt(&child);
    assert_eq!(SEEN.load(Ordering::SeqCst), child.id());
    let _ = child.wait();
}
