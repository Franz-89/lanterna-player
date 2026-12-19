use super::*;
use crate::strings::{Key, Lang};

#[test]
fn the_fallback_dialog_closes_on_its_timer_once_the_run_is_stopped() {
    let stop = AtomicBool::new(false);
    let tick = TDN_TIMER.0 as u32;
    assert!(!withdrawn_on_tick(tick, &stop));
    stop.store(true, Ordering::SeqCst);
    assert!(withdrawn_on_tick(tick, &stop));
    assert!(!withdrawn_on_tick(tick + 1, &stop), "only the timer asks");
}

#[test]
fn the_fallback_asks_to_delete_with_the_words_of_the_main_dialog_and_delete_first() {
    strings::set_language(Lang::En);
    let [primary, secondary] = crate::dialogs::confirm::label_keys(Buttons::DeleteKeep);
    assert!(matches!(
        (primary, secondary),
        (Key::TranslationDeleteModel, Key::TranslationKeepModel)
    ));
    assert_ne!(strings::text(primary), strings::text(secondary));
    assert_eq!(PRIMARY, 101, "the default button is the first one");
}
