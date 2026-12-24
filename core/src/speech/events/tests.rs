use super::*;

#[derive(Debug, Clone, PartialEq)]
enum Ev {
    Number(u32),
    Ask(String),
}

/// A question the way the applications build it: an event that carries the reply slot.
struct Asked {
    reply: ReplySender,
}

fn ask(events: &EventQueue<Asked>, stop: &AtomicBool) -> bool {
    let (reply, rx) = ReplySender::channel();
    events.push(Asked { reply });
    await_reply(rx, stop)
}

#[test]
fn events_keep_their_order_and_wake_once_per_burst() {
    let events = EventQueue::<Ev>::new();
    events.push(Ev::Number(1));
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
    events.push(Ev::Number(2));
    assert_eq!(
        woken.load(Ordering::SeqCst),
        1,
        "the burst has been announced already"
    );
    assert_eq!(events.take(), [Ev::Number(1), Ev::Number(2)]);
    events.push(Ev::Ask("x".into()));
    assert_eq!(woken.load(Ordering::SeqCst), 2);
    assert_eq!(events.take(), [Ev::Ask("x".into())]);
}

#[test]
fn an_event_queued_while_the_waker_is_stored_is_announced() {
    // Queued as the old waker goes, by a push that found no waker to call.
    struct QueuesWhenDropped(Arc<EventQueue<Ev>>);
    impl Drop for QueuesWhenDropped {
        fn drop(&mut self) {
            lock(&self.0.queue).push_back(Ev::Number(1));
        }
    }
    let events = EventQueue::<Ev>::new();
    let old = QueuesWhenDropped(Arc::clone(&events));
    events.set_waker(move || {
        let _ = &old;
    });
    let woken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let w = Arc::clone(&woken);
    events.set_waker(move || {
        w.fetch_add(1, Ordering::SeqCst);
    });
    assert_eq!(woken.load(Ordering::SeqCst), 1);
}

#[test]
fn events_pushed_without_a_waker_are_not_lost() {
    let events = EventQueue::<Ev>::new();
    events.push(Ev::Number(1));
    events.push(Ev::Number(2));
    assert_eq!(events.take(), [Ev::Number(1), Ev::Number(2)]);
    assert!(events.take().is_empty());
}

#[test]
fn a_question_is_answered_once_and_stopping_or_dropping_means_no() {
    let events = EventQueue::<Asked>::new();
    let stop = Arc::new(AtomicBool::new(false));
    let (e, s) = (Arc::clone(&events), Arc::clone(&stop));
    let asker = std::thread::spawn(move || ask(&e, &s));
    let question = loop {
        if let Some(q) = events.take().pop() {
            break q;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    question.reply.answer(true);
    question.reply.answer(false);
    assert!(asker.join().unwrap());

    // The window stops caring: the asker ends with no.
    let (e, s) = (Arc::clone(&events), Arc::clone(&stop));
    let asker = std::thread::spawn(move || ask(&e, &s));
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
    let events = EventQueue::<Asked>::new();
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
    assert!(!ask(&events, &stop));
    dropper.join().unwrap();
}

#[test]
fn clones_of_a_reply_are_the_same_question() {
    let (a, _rx) = ReplySender::channel();
    let (b, _rx2) = ReplySender::channel();
    assert!(a.same(&a.clone()));
    assert!(!a.same(&b));
}

#[test]
fn the_file_session_only_goes_up() {
    let before = file_session();
    let now = file_changed();
    assert!(now > before && file_session() == now);
}
