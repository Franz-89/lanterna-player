//! The measured heights of the wrapped texts, kept while a panel is open: its rows are made again on every change and
//! every reading, and most of their texts stay the same.

use std::collections::HashMap;

/// What a height depends on besides the text and the width.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoteSetting {
    /// The code of the interface language: it chooses the font.
    pub language: &'static str,
    /// The scale of the screen, 1.0 where the measured height does not depend on it.
    pub scale: f32,
}

#[derive(Default)]
pub(in crate::panels) struct NoteHeights {
    /// By language, bits of the width and bits of the scale, then by text.
    heights: HashMap<(&'static str, u32, u32), HashMap<String, f32>>,
    len: usize,
}

impl NoteHeights {
    /// Readings and progress texts change often: past this many texts the measuring starts over.
    pub(super) const MAX: usize = 512;

    pub(in crate::panels) fn get(
        &mut self,
        text: &str,
        width: f32,
        setting: NoteSetting,
        measure: impl FnOnce() -> f32,
    ) -> f32 {
        let key = (setting.language, width.to_bits(), setting.scale.to_bits());
        if let Some(height) = self.heights.get(&key).and_then(|texts| texts.get(text)) {
            return *height;
        }
        if self.len >= Self::MAX {
            self.heights.clear();
            self.len = 0;
        }
        let height = measure();
        self.heights
            .entry(key)
            .or_default()
            .insert(text.to_owned(), height);
        self.len += 1;
        height
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_measured_once_for_each_width_language_and_scale() {
        let mut heights = NoteHeights::default();
        let mut measured = 0;
        let mut ask = |text: &str, width, language, scale| {
            heights.get(text, width, NoteSetting { language, scale }, || {
                measured += 1;
                measured as f32
            })
        };
        assert_eq!(ask("a", 312.0, "en", 1.0), 1.0);
        assert_eq!(ask("a", 312.0, "en", 1.0), 1.0, "kept");
        assert_eq!(ask("b", 312.0, "en", 1.0), 2.0);
        assert_eq!(ask("a", 200.0, "en", 1.0), 3.0);
        assert_eq!(ask("a", 312.0, "ja", 1.0), 4.0);
        assert_eq!(ask("a", 312.0, "en", 2.0), 5.0);
        assert_eq!(ask("a", 312.0, "en", 1.0), 1.0, "the first is still there");
    }

    #[test]
    fn the_kept_heights_are_bounded() {
        let mut heights = NoteHeights::default();
        let setting = NoteSetting {
            language: "en",
            scale: 1.0,
        };
        for i in 0..NoteHeights::MAX * 3 {
            heights.get(&i.to_string(), 312.0, setting, || 1.0);
            let kept: usize = heights.heights.values().map(HashMap::len).sum();
            assert_eq!(kept, heights.len);
            assert!(kept <= NoteHeights::MAX);
        }
    }
}
