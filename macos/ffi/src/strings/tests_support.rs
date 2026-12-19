use super::*;

pub enum Lang {
    En,
}

/// Loads the English texts of the shared translation file (the tests assert on them).
pub fn set_language(_: Lang) {
    // The Mac file comes last: its texts win, as in the generated tables.
    let shared = include_str!("../../../../shared/i18n/en.toml");
    let mac = include_str!("../../../i18n/en.toml");
    let texts = shared
        .lines()
        .chain(mac.lines())
        .filter_map(|line| {
            let (key, value) = line.split_once(" = ")?;
            let value = value.trim().strip_prefix('"')?.strip_suffix('"')?;
            Some((
                key.trim().to_string(),
                value.replace("\\n", "\n").replace("\\\"", "\""),
            ))
        })
        .collect();
    set_texts(texts);
}

#[test]
fn placeholders_are_filled() {
    set_language(Lang::En);
    assert_eq!(
        text_with(
            Key::SpeechDownloadItem,
            &[("name", "Engine"), ("size", "20")]
        ),
        "• Engine: 20 MB"
    );
}
