use super::*;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

#[test]
fn a_question_is_answered_once_and_stopping_or_dropping_means_no() {
    let events = Events::new();
    let stop = Arc::new(AtomicBool::new(false));
    let (e, s) = (Arc::clone(&events), Arc::clone(&stop));
    let asker = std::thread::spawn(move || ask_unless_stopped(&e, 7, "Download?".into(), &s));
    let question = loop {
        if let Some(SpeechEvent::Ask {
            session: 7,
            question,
        }) = events.take().pop()
        {
            break question;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(question.text, "Download?");
    question.answer(true);
    question.answer(false);
    assert!(asker.join().unwrap());

    // The window stops caring: the asker ends with no.
    let (e, s) = (Arc::clone(&events), Arc::clone(&stop));
    let asker = std::thread::spawn(move || ask_unless_stopped(&e, 8, "again".into(), &s));
    loop {
        if !events.take().is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    stop.store(true, Ordering::SeqCst);
    let began = std::time::Instant::now();
    assert!(!asker.join().unwrap());
    assert!(began.elapsed() < Duration::from_secs(3));
}

#[test]
fn a_dropped_question_is_a_no() {
    let events = Events::new();
    let stop = AtomicBool::new(false);
    let e = Arc::clone(&events);
    let dropper = std::thread::spawn(move || {
        loop {
            if !e.take().is_empty() {
                return; // the event, and the question in it, is dropped
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    });
    assert!(!ask_unless_stopped(&events, 1, "x".into(), &stop));
    dropper.join().unwrap();
}
