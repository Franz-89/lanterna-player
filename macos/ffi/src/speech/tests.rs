use super::*;

#[test]
fn events_keep_their_order_and_wake_once_per_burst() {
    let events = Events::new();
    events.push(SpeechEvent::ModelsDeleted(Some(true)));
    let woken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let w = Arc::clone(&woken);
    events.set_waker(move || {
        w.fetch_add(1, Ordering::SeqCst);
    });
    assert_eq!(
        woken.load(Ordering::SeqCst),
        1,
        "what was queued before is announced"
    );
    events.push(SpeechEvent::ModelsDeleted(Some(false)));
    assert_eq!(
        woken.load(Ordering::SeqCst),
        1,
        "the burst has been announced already"
    );
    assert_eq!(
        events.take(),
        [
            SpeechEvent::ModelsDeleted(Some(true)),
            SpeechEvent::ModelsDeleted(Some(false))
        ]
    );
    events.push(SpeechEvent::ModelsDeleted(Some(true)));
    assert_eq!(woken.load(Ordering::SeqCst), 2);
}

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

#[test]
fn the_file_session_only_goes_up() {
    let before = file_session();
    let now = file_changed();
    assert!(now > before && file_session() == now);
}
