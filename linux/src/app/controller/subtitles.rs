//! The second subtitle, its delay and position, and the audio alignment of the subtitles, as the
//! controller sends them to the player.

use super::*;

impl Controller {
    /// The open file's second subtitle and synchronized copy, as the core last reported them.
    pub fn subtitle_preferences(&self) -> SubtitlePrefs {
        self.sub_prefs.borrow().1.clone()
    }

    /// The queue the alignment worker reports to; it comes back as [`Update::SubtitleSync`].
    pub(crate) fn bridge(&self) -> Arc<Bridge> {
        self.bridge.clone()
    }

    /// Asks the core for the open file's subtitle preferences (the answer is
    /// [`Update::SubtitlePrefs`]).
    pub fn read_subtitle_preferences(&self) {
        self.on_subtitles(|_| Ok(()));
    }

    /// Runs `apply` on the player's queue for the open file only, then reports the preferences
    /// that result.
    pub(crate) fn on_subtitles(
        &self,
        apply: impl FnOnce(&Player) -> CoreResult<()> + Send + 'static,
    ) {
        let Some(path) = self.media.borrow().as_ref().map(|m| m.path.clone()) else {
            return;
        };
        let bridge = self.bridge.clone();
        self.run("subtitle preferences", None, move |p| {
            if p.state().path.as_deref() == Some(path.as_str()) {
                apply(p)?;
                bridge.push(Raw::SubtitlePrefs {
                    path,
                    prefs: p.subtitle_preferences(),
                });
            }
            Ok(())
        });
    }

    /// Selects the second subtitle (`None` turns it off).
    pub fn select_secondary(&self, id: Option<i64>) {
        self.on_subtitles(move |p| p.select_secondary_subtitle(id));
    }

    /// Moves the second subtitle's delay by `step_ms`; `None` resets it.
    pub fn change_secondary_delay(&self, step_ms: Option<i64>) {
        self.on_subtitles(move |p| {
            let delay = p.subtitle_preferences().secondary_delay.unwrap_or_default();
            let ms = step_ms.map_or(0, |step| {
                crate::menus::delay_millis(delay).saturating_add(step)
            });
            p.set_secondary_subtitle_delay(ms as f64 / 1000.0)
        });
    }

    /// Sets the vertical position of the second subtitle, in percent.
    pub fn set_secondary_position(&self, position: u8) {
        self.on_subtitles(move |p| p.set_secondary_subtitle_position(position));
    }
}
