//! Subtitles drawn by the host instead of mpv.
//!
//! A host that draws through the render API projects the sphere of a 360 video itself: what mpv draws
//! into the flat picture would be bent with it. While such a video plays the host turns mpv's subtitles
//! off here, reads the text of both tracks and draws it flat over the view. Everything else that shows
//! or hides subtitles (a new file, a second track, a translation on its way) goes through the same
//! place, so none of it brings mpv's copy back.

use super::*;

/// The text of this moment for a host that draws the subtitles, empty where there is none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostSubtitles {
    pub primary: String,
    pub secondary: String,
    /// Where the second track rests, in percent of the height as mpv's `secondary-sub-pos`; 100 is the
    /// place of the primary one.
    pub secondary_position: u8,
}

/// A line of [`HostSubtitles`] placed over the view, in the units of the height given.
#[derive(Debug, Clone, PartialEq)]
pub struct HostSubtitleLine {
    pub text: String,
    /// The font size.
    pub size: f64,
    /// The top of the line, and how tall it is.
    pub top: f64,
    pub height: f64,
}

/// The space under the subtitles while the bar is hidden, as a part of the height (mpv's own margin).
const MARGIN: f64 = 0.05;
/// The font size as a part of the height, and its limits.
const FONT: f64 = 1.0 / 22.0;
const FONT_MIN: f64 = 16.0;
const FONT_MAX: f64 = 42.0;
/// The height of a line as a part of its font size.
const LINE: f64 = 1.3;

impl HostSubtitles {
    /// The lines from the lowest up, for a view `height` tall. `strip` is what the bar takes at the
    /// bottom and `shown` how far it is on screen (0 to 1): the text rises with it. The second track is
    /// smaller and never covers the primary one.
    pub fn lines(&self, height: f64, strip: f64, shown: f64) -> Vec<HostSubtitleLine> {
        let rest = height * MARGIN;
        let lift = (strip - rest).max(0.0) * shown.clamp(0.0, 1.0);
        let bottom = height - rest - lift;
        let size = (height * FONT).clamp(FONT_MIN, FONT_MAX);
        let mut lines = Vec::new();
        let top = stack(&mut lines, &self.primary, size, bottom);
        let above = height * f64::from(100u8.saturating_sub(self.secondary_position)) / 100.0;
        // At the highest positions the text rests against the top of the view, as mpv's does.
        let size = size * SECONDARY_SCALE;
        let own = text_lines(&self.secondary).count() as f64 * line_height(size);
        stack(
            &mut lines,
            &self.secondary,
            size,
            (bottom - above).max(own).min(top),
        );
        lines
    }
}

fn line_height(size: f64) -> f64 {
    (size * LINE).round()
}

/// The lines from the last one up, without the empty ones.
fn text_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().rev().filter(|line| !line.trim().is_empty())
}

/// Adds the lines of `text` upwards from `bottom`; returns where they end.
fn stack(lines: &mut Vec<HostSubtitleLine>, text: &str, size: f64, bottom: f64) -> f64 {
    let height = line_height(size);
    let mut top = bottom;
    for line in text_lines(text) {
        top -= height;
        lines.push(HostSubtitleLine {
            text: line.to_owned(),
            size,
            top,
            height,
        });
    }
    top
}

/// Who draws the subtitles, and whether the primary ones are wanted now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SubtitleShow {
    pub(super) by_host: bool,
    /// `false` while the translation of the original is on its way.
    pub(super) primary: bool,
}

impl Default for SubtitleShow {
    fn default() -> Self {
        Self {
            by_host: false,
            primary: true,
        }
    }
}

/// The tracks a change tells mpv about. A track that is not concerned is left alone: a write in the
/// middle of a screenshot, which hides both, would bring it into the picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shows {
    Primary,
    Secondary,
    Both,
}

impl Shared {
    /// Changes who draws the subtitles or whether they are wanted, and tells mpv.
    pub(super) fn show_subtitles_as(
        &self,
        tracks: Shows,
        change: impl FnOnce(&mut SubtitleShow),
    ) -> Result<()> {
        let mut show = lock(&self.subtitle_show);
        change(&mut show);
        for (name, visible, other) in [
            (
                "sub-visibility",
                show.primary && !show.by_host,
                Shows::Secondary,
            ),
            ("secondary-sub-visibility", !show.by_host, Shows::Primary),
        ] {
            if tracks == other {
                continue;
            }
            let _options = self.lock_to_set(name);
            self.mpv
                .set_property_string(name, if visible { "yes" } else { "no" })?;
        }
        Ok(())
    }
}

impl Player {
    /// The host draws the subtitles from [`Self::host_subtitles`] (`true`), or mpv does. It holds for the
    /// files opened later too.
    pub fn set_subtitles_on_host(&self, on: bool) -> Result<()> {
        self.alive()?
            .show_subtitles_as(Shows::Both, |show| show.by_host = on)
    }

    /// What the host has to draw now. Call it off the UI thread.
    pub fn host_subtitles(&self) -> Result<HostSubtitles> {
        let s = self.alive()?;
        let wanted = lock(&s.subtitle_show).primary;
        // mpv has no text for a track that is off or made of pictures.
        let text = |name| s.mpv.get_property_string(name).unwrap_or_default();
        Ok(HostSubtitles {
            primary: if wanted {
                text("sub-text")
            } else {
                String::new()
            },
            secondary: text("secondary-sub-text"),
            secondary_position: self
                .subtitle_preferences()
                .secondary_position
                .unwrap_or(SECONDARY_SUBTITLE_POSITION)
                .min(SECONDARY_SUBTITLE_MAX_POSITION),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn subtitles(primary: &str, secondary: &str) -> HostSubtitles {
        HostSubtitles {
            primary: primary.into(),
            secondary: secondary.into(),
            secondary_position: SECONDARY_SUBTITLE_POSITION,
        }
    }

    #[test]
    fn the_text_rises_with_the_bar_and_empty_lines_are_left_out() {
        let both = subtitles("one\n \ntwo\r\n", "");
        let bottom = |shown| {
            let lines = both.lines(660.0, 100.0, shown);
            assert_eq!(
                lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(),
                ["two", "one"]
            );
            lines[0].top + lines[0].height
        };
        assert_eq!(bottom(0.0), 660.0 - 33.0);
        assert_eq!(bottom(1.0), 560.0);
        // A strip lower than the margin lifts nothing.
        let low = both.lines(660.0, 10.0, 1.0);
        assert_eq!(low[0].top + low[0].height, 627.0);
        assert!(subtitles("", " \n").lines(660.0, 100.0, 1.0).is_empty());
    }

    #[test]
    fn the_font_follows_the_height_within_limits() {
        let size = |height| subtitles("a", "").lines(height, 0.0, 0.0)[0].size;
        assert_eq!(size(100.0), 16.0);
        assert_eq!(size(660.0), 30.0);
        assert_eq!(size(2000.0), 42.0);
    }

    #[test]
    fn the_second_track_is_smaller_and_never_covers_the_primary_one() {
        let lines = subtitles("one", "second").lines(1000.0, 0.0, 0.0);
        assert_eq!(lines[1].size, lines[0].size * SECONDARY_SCALE);
        assert_eq!(lines[1].top + lines[1].height, 950.0 - 180.0);
        // Alone it keeps its place.
        assert_eq!(
            subtitles("", "second").lines(1000.0, 0.0, 0.0)[0].top,
            lines[1].top
        );
        // The highest position: the text stays whole, against the top.
        let mut highest = subtitles("one", "a\nb");
        highest.secondary_position = 0;
        assert_eq!(highest.lines(660.0, 100.0, 1.0)[2].top, 0.0);
        let tall = subtitles("1\n2\n3\n4\n5", "second").lines(1000.0, 0.0, 0.0);
        assert!(tall[5].top + tall[5].height <= tall[4].top);
    }
}
