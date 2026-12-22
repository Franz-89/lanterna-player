//! The widths of the texts of the bar.

use crate::common::text::{TemplateMode, format_template};
use crate::common::time_format::format_clock_compact;
use crate::input::Texts;
use crate::theme::{BAR_TIME_PAD, FONT_BODY};

/// Width of a digit of the times before their font is known.
const DIGIT_W: f32 = 7.4;

/// The width of `text` at a font of `size`, without the font: a wide character takes a whole size.
pub fn rough_width(text: &str, size: f32) -> f32 {
    sum_width(text, size, size * 0.60)
}

fn sum_width(text: &str, wide: f32, other: f32) -> f32 {
    text.chars()
        .map(|c| if c.len_utf8() >= 3 { wide } else { other })
        .sum()
}

/// The widest texts the two times of a file show, elapsed and total: their digits are all zeros, and the total
/// has the sign of the remaining time, so that the row keeps its place while they run and when they switch.
pub fn widest_times(duration: f64, text: Texts) -> (String, String) {
    if !duration.is_finite() || duration <= 0.0 {
        return ("0:00".into(), "0:00".into());
    }
    let zeros: String = format_clock_compact(duration)
        .chars()
        .map(|c| if c.is_ascii_digit() { '0' } else { c })
        .collect();
    let remaining = format_template(
        text("remaining_time"),
        &[("time", &zeros)],
        TemplateMode::SinglePass,
    );
    (zeros, remaining)
}

/// The width of the control of a time whose text is `text_w` wide.
pub fn time_width(text_w: f32) -> f32 {
    text_w + BAR_TIME_PAD
}

/// The width of a time before its font is known.
pub fn rough_time_width(text: &str) -> f32 {
    sum_width(text, FONT_BODY, DIGIT_W)
}

#[cfg(test)]
mod tests;
