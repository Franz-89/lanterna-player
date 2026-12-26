//! Random orders of scrolls, new widths, new lines and keys, each from a fixed seed, against a layout with
//! every row measured: what shows must be the same, and a scroll must move by what was asked.

use super::*;

const SEEDS: u64 = 60;
const STEPS: usize = 120;

/// Xorshift: the same seed gives the same order.
struct Random(u64);

impl Random {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

type Measure = fn(&str, f32) -> f32;

/// Wider characters than the model reckons with: estimates are short.
fn roomy(text: &str, width: f32) -> f32 {
    let wide = text.starts_with('あ');
    let per_line = (width / if wide { 16.0 } else { 9.0 }).floor().max(1.0) as usize;
    18.0 * text.chars().count().div_ceil(per_line).max(1) as f32
}

/// Narrower ones: estimates are tall.
fn narrow(text: &str, width: f32) -> f32 {
    let wide = text.starts_with('あ');
    let per_line = (width / if wide { 9.0 } else { 4.5 }).floor().max(1.0) as usize;
    18.0 * text.chars().count().div_ceil(per_line).max(1) as f32
}

fn text(random: &mut Random) -> String {
    let unit = if random.below(4) == 0 { "あ" } else { "w" };
    let most = if random.below(20) == 0 { 900 } else { 120 };
    unit.repeat(1 + random.below(most) as usize)
}

/// The tops of every row, all measured.
fn reference(panel: &TranscriptPanel, lines: &[Line], measure: Measure) -> Vec<f64> {
    let width = (panel.width - 2.0 * 16.0 - crate::theme::TIME_W).max(0.0);
    let mut tops = vec![0.0];
    for line in lines {
        let translation = line
            .translation
            .as_deref()
            .filter(|_| panel.translations_shown())
            .map_or(0.0, |t| 2.0 + measure(t, width));
        let row = 12.0 + measure(&line.text, width) + translation;
        tops.push(tops[tops.len() - 1] + f64::from(row));
    }
    tops
}

/// Where the view is in the measured layout, having checked that what shows is that layout.
fn position(panel: &TranscriptPanel, lines: &[Line], measure: Measure, case: &str) -> f64 {
    let tops = reference(panel, lines, measure);
    let visible = panel.visible_lines();
    let first = visible.start;
    let at = tops[first] - f64::from(panel.line_rect(first).y);
    for i in visible {
        let row = panel.line_rect(i);
        assert!(
            (f64::from(row.y) - (tops[i] - at)).abs() < 0.1,
            "{case}: line {i} at {}, not {}",
            row.y,
            tops[i] - at
        );
        assert_eq!(f64::from(row.h), tops[i + 1] - tops[i], "{case}: line {i}");
    }
    let max = (tops[lines.len()] - f64::from(panel.list_rect().h)).max(0.0);
    assert!(at > -0.1 && at < max + 0.1, "{case}: at {at} of {max}");
    at
}

#[test]
fn what_shows_is_what_a_fully_measured_list_shows() {
    let now = Instant::now();
    for seed in 1..=SEEDS {
        let random = &mut Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let count = 1 + random.below(300) as usize;
        let mut all: Vec<Line> = (0..count).map(line).collect();
        for l in &mut all {
            l.text = text(random);
        }
        let mut measure: Measure = if seed % 2 == 0 { narrow } else { roomy };
        let mut panel = TranscriptPanel::new(432.0, 320.0);
        panel.update(view(&all, None), now, &mut measure);
        let mut current = None;
        for step in 0..STEPS {
            let at = position(&panel, &all, measure, &format!("seed {seed} step {step}"));
            let tops = reference(&panel, &all, measure);
            let max = (tops[all.len()] - f64::from(panel.list_rect().h)).max(0.0);
            let thumb = panel.thumb().map(|t| t.y);
            let mut scrolled = None;
            let what = random.below(10);
            match what {
                0..=3 => {
                    let delta = random.below(401) as f32 - 200.0;
                    panel.scroll_by(delta, now, &mut measure);
                    scrolled = Some(delta);
                }
                4 => {
                    let width = 360.0 + random.below(500) as f32;
                    let height = 160.0 + random.below(400) as f32;
                    panel.set_size(width, height, &mut measure);
                }
                5 => {
                    let i = random.below(all.len() as u64) as usize;
                    all[i].translation = Some(text(random));
                    panel.update(view(&all, current), now, &mut measure);
                }
                6 => {
                    let mut new = line(all.len());
                    new.text = text(random);
                    all.push(new);
                    panel.update(view(&all, current), now, &mut measure);
                }
                7 => {
                    current = Some(random.below(all.len() as u64) as usize);
                    panel.update(view(&all, current), now, &mut measure);
                }
                8 => {
                    let keys = [
                        PanelKey::Home,
                        PanelKey::End,
                        PanelKey::Line(1),
                        PanelKey::Line(-1),
                        PanelKey::Page(1),
                        PanelKey::Page(-1),
                    ];
                    panel.key(keys[random.below(6) as usize], &mut measure);
                }
                _ => {
                    panel.forget_heights(&mut measure);
                    panel.update(view(&all, current), now, &mut measure);
                }
            }
            let case = format!("seed {seed} step {step} op {what}");
            let after = position(&panel, &all, measure, &case);
            if let Some(delta) = scrolled {
                let expected = (at + f64::from(delta)).clamp(0.0, max);
                assert!(
                    (after - expected).abs() < 0.1,
                    "{case}: {at} by {delta} gives {after}, not {expected}"
                );
                if let (Some(before), Some(thumb)) = (thumb, panel.thumb().map(|t| t.y)) {
                    let against = (thumb - before) * delta.signum();
                    assert!(
                        against > -0.01,
                        "{case}: thumb {before} to {thumb} by {delta}"
                    );
                }
            }
            if let (8, Part::Line(focused)) = (what, panel.focus) {
                let row = panel.line_rect(focused);
                let list = panel.list_rect();
                let whole = row.y > -0.1 && row.bottom() < list.bottom() + 0.1;
                assert!(
                    whole || row.h > list.h && row.y.abs() < list.h,
                    "{case}: {row:?}"
                );
            }
        }
    }
}
