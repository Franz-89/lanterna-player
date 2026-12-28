use std::sync::Arc;
use std::sync::atomic::Ordering;

use super::on_ctrl_c;

#[test]
fn one_flag_for_the_program_not_yet_set() {
    let (first, second) = (on_ctrl_c(), on_ctrl_c());
    assert!(Arc::ptr_eq(&first, &second));
    assert!(!first.load(Ordering::SeqCst));
}
