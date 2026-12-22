//! The keyboard table: the one list that `map_key` and the shortcuts panel both read. The rows are
//! kept by topic in the files below and joined in this order, which is the lookup order.

use super::*;

mod general;
mod images;
mod model;
mod playback;
mod window;

const PARTS: [&[Binding]; 5] = [
    playback::ROWS,
    window::ROWS,
    images::ROWS,
    model::ROWS,
    general::ROWS,
];

const LEN: usize = {
    let mut n = 0;
    let mut i = 0;
    while i < PARTS.len() {
        n += PARTS[i].len();
        i += 1;
    }
    n
};

const JOINED: [Binding; LEN] = {
    let mut out = [PARTS[0][0]; LEN];
    let mut at = 0;
    let mut i = 0;
    while i < PARTS.len() {
        let mut j = 0;
        while j < PARTS[i].len() {
            out[at] = PARTS[i][j];
            at += 1;
            j += 1;
        }
        i += 1;
    }
    out
};

/// The keyboard table: the single source of `map_key` and of the shortcuts panel.
pub static BINDINGS: &[Binding] = &JOINED;
