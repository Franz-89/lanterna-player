use std::cell::Cell;
use std::collections::HashMap;
use std::sync::OnceLock;

use super::*;
use crate::settings::ui_language::UI_LANGUAGES;

type Catalog = HashMap<&'static str, &'static str>;

fn catalogs() -> &'static HashMap<&'static str, Catalog> {
    static CATALOGS: OnceLock<HashMap<&'static str, Catalog>> = OnceLock::new();
    CATALOGS.get_or_init(|| {
        let read = |code: &str| {
            let path = format!("{}/../shared/i18n/{code}.toml", env!("CARGO_MANIFEST_DIR"));
            let table: toml::Table = std::fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("{path}: {e}"))
                .parse()
                .unwrap();
            table
                .into_iter()
                .map(|(id, value)| {
                    let text = value.as_str().unwrap().to_owned();
                    (&*id.leak(), &*text.leak())
                })
                .collect()
        };
        UI_LANGUAGES.map(|(code, _)| (code, read(code))).into()
    })
}

thread_local! {
    static LANGUAGE: Cell<&'static str> = const { Cell::new("it") };
}

/// The language of the texts of this test.
pub(super) fn set_language(code: &'static str) {
    LANGUAGE.set(code);
}

pub(super) fn t_in(code: &str, id: &str) -> &'static str {
    catalogs()[code]
        .get(id)
        .unwrap_or_else(|| panic!("no text called {id}"))
}

/// The language and scale the models under test measure their texts in.
pub(super) fn setting() -> std::rc::Rc<dyn Fn() -> settings::NoteSetting> {
    std::rc::Rc::new(|| settings::NoteSetting {
        language: LANGUAGE.get(),
        scale: 1.0,
    })
}

/// The text of a catalog entry, for the models under test.
pub(super) fn t(id: &'static str) -> &'static str {
    t_in(LANGUAGE.get(), id)
}

pub(super) fn fill(id: &'static str, values: &[(&str, &str)]) -> String {
    text::fill(&t, id, values)
}

#[test]
fn every_listed_text_is_in_every_language() {
    for (code, catalog) in catalogs() {
        for id in text_ids() {
            assert!(catalog.contains_key(id), "{code}: {id}");
        }
    }
    let mut sorted = text_ids().to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted, text_ids(), "sorted, each once");
}

#[test]
fn the_words_for_a_run_that_ended_are_in_every_language() {
    // Only said to a screen reader, so no panel asks for them.
    for (code, catalog) in catalogs() {
        for id in ["transcript_done", "transcript_translation_done"] {
            assert!(catalog.contains_key(id), "{code}: {id}");
        }
    }
}

#[test]
fn the_close_button_stays_inside_a_narrow_panel() {
    assert_eq!(close_rect(SETTINGS_W).right(), SETTINGS_W - SETTINGS_PAD);
    assert_eq!(close_rect(40.0).x, 0.0);
}

#[test]
fn stops_go_round_the_ends() {
    assert_eq!(step_stop(&[1, 2, 3], 3, 1), Some(1));
    assert_eq!(step_stop(&[1, 2, 3], 1, -1), Some(3));
    assert_eq!(step_stop(&[1, 2, 3], 9, 1), Some(2), "a stop that is gone");
    assert_eq!(step_stop::<i32>(&[], 1, 1), None);
}
