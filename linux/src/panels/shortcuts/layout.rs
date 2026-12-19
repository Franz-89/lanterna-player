//! The geometry of the shortcuts panel: the chips of each shortcut, the columns and what is placed where.

use super::*;

/// A clickable part of the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Close,
}

/// Which font a width is asked for: the key caps or the descriptions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Face {
    Cap,
    Desc,
}

/// Measures a text in dip for a face; the application passes DirectWrite, the tests a fake.
pub type Measure<'a> = &'a dyn Fn(&str, Face) -> f32;

// Dip.
pub(super) const MAX_W: f32 = 1000.0;
pub(super) const COL_MIN_W: f32 = 290.0;
pub(super) const COL_GAP: f32 = 24.0;
pub(super) const TITLE_H: f32 = 30.0;
pub(super) const GROUP_GAP: f32 = 16.0;
pub(super) const ENTRY_H: f32 = 30.0;
pub(super) const CHIP_H: f32 = 22.0;
pub(super) const CHIP_PAD: f32 = 7.0;
pub(super) const CHIP_GAP: f32 = 4.0;
pub(super) const SLASH_W: f32 = 16.0;
pub(super) const LINE_H: f32 = 28.0;
pub(super) const DESC_H: f32 = 24.0;
/// Least room between a description and the keys beside it.
pub(super) const DESC_GAP: f32 = 14.0;
pub(super) const LINE: f32 = 48.0;
pub(super) const BOTTOM_PAD: f32 = 16.0;

pub(super) fn chip_w(cap: &str, measure: Measure) -> f32 {
    (measure(cap, Face::Cap).ceil() + 2.0 * CHIP_PAD).max(CHIP_H)
}

/// Where the parts of one entry sit, relative to the entry's rectangle.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct EntryLayout {
    pub(crate) chips: Vec<(String, Rect)>,
    pub(crate) slashes: Vec<Rect>,
    pub(crate) desc: Rect,
    pub(crate) height: f32,
}

/// The description on the left, the keys right-aligned to the column edge; when both do not fit on one
/// line the keys move to their own lines below the description, still right-aligned.
pub(super) fn layout_entry(e: &Entry, col_w: f32, measure: Measure) -> EntryLayout {
    let widths: Vec<Vec<f32>> = e
        .alternatives
        .iter()
        .map(|ch| ch.iter().map(|c| chip_w(c, measure)).collect())
        .collect();
    let chord_w =
        |w: &Vec<f32>| w.iter().sum::<f32>() + CHIP_GAP * w.len().saturating_sub(1) as f32;
    let keys_w: f32 =
        widths.iter().map(chord_w).sum::<f32>() + SLASH_W * widths.len().saturating_sub(1) as f32;
    let desc_w = measure(&e.description, Face::Desc).ceil();
    let beside = desc_w + DESC_GAP + keys_w <= col_w;
    // Chords per line: all of them beside the description, else as many as fit the column.
    let mut lines: Vec<Vec<usize>> = vec![Vec::new()];
    let mut used = 0.0_f32;
    for (i, w) in widths.iter().enumerate() {
        let need = chord_w(w) + if used > 0.0 { SLASH_W } else { 0.0 };
        if !beside && used > 0.0 && used + need > col_w {
            lines.push(Vec::new());
            used = 0.0;
        }
        used += chord_w(w) + if used > 0.0 { SLASH_W } else { 0.0 };
        lines.last_mut().unwrap().push(i);
    }
    let (top, row_h) = if beside {
        (0.0, ENTRY_H)
    } else {
        (DESC_H, LINE_H)
    };
    let (mut chips, mut slashes) = (Vec::new(), Vec::new());
    for (l, line) in lines.iter().enumerate() {
        let line_w: f32 = line.iter().map(|&i| chord_w(&widths[i])).sum::<f32>()
            + SLASH_W * line.len().saturating_sub(1) as f32;
        let (mut x, y) = (col_w - line_w, top + l as f32 * row_h);
        for (n, &i) in line.iter().enumerate() {
            if n > 0 {
                slashes.push(Rect::new(x, y, SLASH_W, row_h));
                x += SLASH_W;
            }
            for (j, cap) in e.alternatives[i].iter().enumerate() {
                if j > 0 {
                    x += CHIP_GAP;
                }
                let w = widths[i][j];
                chips.push((
                    cap.clone(),
                    Rect::new(x, y + (row_h - CHIP_H) / 2.0, w, CHIP_H),
                ));
                x += w;
            }
        }
    }
    if beside {
        EntryLayout {
            chips,
            slashes,
            desc: Rect::new(0.0, 0.0, col_w - keys_w - DESC_GAP, ENTRY_H),
            height: ENTRY_H,
        }
    } else {
        EntryLayout {
            chips,
            slashes,
            desc: Rect::new(0.0, 0.0, col_w, DESC_H),
            height: DESC_H + lines.len() as f32 * LINE_H + 4.0,
        }
    }
}

/// One placed line of the panel: a topic title or an entry.
#[derive(Debug, Clone)]
pub(super) struct Placed {
    pub(crate) group: usize,
    /// `None` for the title of the group.
    pub(crate) entry: Option<usize>,
    /// Panel-local, unscrolled.
    pub(crate) rect: Rect,
    pub(crate) parts: Option<EntryLayout>,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Layout {
    #[cfg(test)]
    pub(crate) columns: usize,
    pub(crate) placed: Vec<Placed>,
    pub(crate) content_h: f32,
}
