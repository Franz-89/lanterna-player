use super::*;
use crate::strings::Lang;
use lanterna_core::speech::model_policy::{self, Gpu};
use std::sync::atomic::AtomicBool;

#[test]
fn a_mac_that_cannot_translate_is_told_about_its_chip_or_its_memory() {
    strings::set_language(Lang::En);
    let said = |gpu, vram| {
        text(Sentence::CannotTranslate {
            why: model_policy::Why::NeedsGpu { gib_needed: 2.0 },
            capacity: model_policy::Capacity {
                gpu,
                vram,
                cpu: model_policy::CpuState::Untested,
            },
        })
    };
    assert!(said(Gpu::None, 0).contains("Apple"));
    let memory = said(Gpu::Discrete, 1 << 30);
    assert!(
        memory.contains('8') && !memory.contains("Apple"),
        "{memory}"
    );
    assert!(!text(Sentence::NoTranslationEngine).is_empty());
}

#[test]
fn a_question_reaches_the_window_through_the_queue() {
    use lanterna_core::speech::platform::Ask;
    let events = Events::new();
    let platform = MacPlatform::new(Arc::clone(&events), None);
    let asker = std::thread::spawn(move || {
        let ask = Ask {
            session: 7,
            translation: false,
            kind: super::super::AskKind::Download,
            text: "Download?".into(),
        };
        platform.ask(ask, &Arc::new(AtomicBool::new(false)))
    });
    let question = loop {
        if let Some(SpeechEvent::Ask {
            session: 7,
            question,
        }) = events.take().pop()
        {
            break question;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    question.answer(true);
    assert!(asker.join().unwrap());
}
