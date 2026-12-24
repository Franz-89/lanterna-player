//! When the skip and next-episode buttons may show, what the clock does with them in one beat, and
//! which keys act on the next-episode button. Pure rules; the apps own the windows and the clock.

use super::sleep::SleepSetting;

/// What the apps know when they ask whether the buttons over the video may show.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PromptFacts {
    /// A file is open.
    pub has_media: bool,
    /// A file is still loading.
    pub loading: bool,
    /// The open file is an episode of a series (the profile has series features).
    pub series_profile: bool,
    /// The window is picture-in-picture: no button fits there.
    pub pip: bool,
    /// A TV plays instead of this window.
    pub casting: bool,
    /// The file reached its end.
    pub eof_reached: bool,
    /// A panel (settings, gear, playlist...) is open or still fading out.
    pub overlay_open: bool,
    /// A modal question waits for its answer: its file must not be replaced meanwhile.
    pub question_open: bool,
}

/// Whether the prompts over the video may show now.
pub fn prompts_allowed(facts: PromptFacts) -> bool {
    facts.has_media
        && !facts.loading
        && facts.series_profile
        && !facts.pip
        && !facts.casting
        && !facts.eof_reached
        && !facts.overlay_open
        && !facts.question_open
}

/// What one beat of the clock does with the prompts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TickPlan {
    /// Run the next-episode and skip ticks.
    Prompts,
    /// Neither countdown runs and no prompt shows: hidden prompts do not use up the automatic skip
    /// or the countdown. This is also the beat in which the sleep timer fired, or while its pause
    /// is on its way: no tick may start a file or seek.
    Hold,
}

/// `sleep_holding`: the sleep timer fired in this beat or its pause is still on its way.
pub fn tick_plan(sleep_holding: bool, prompts_allowed: bool) -> TickPlan {
    if sleep_holding || !prompts_allowed {
        TickPlan::Hold
    } else {
        TickPlan::Prompts
    }
}

/// Whether "next episode automatically" is on and nothing forbids it: no repeat-file, no A-B loop
/// and no end-of-file sleep timer.
pub fn autoplay_settings_enabled(
    auto_next: bool,
    sleep: SleepSetting,
    repeat_file: bool,
    ab_loop_set: bool,
) -> bool {
    auto_next && sleep != SleepSetting::EndOfFile && !repeat_file && !ab_loop_set
}

/// Whether the countdown may run for this file: the settings allow it, the file is long enough or
/// has credits (`has_trigger`), the next file is the following episode (`candidate`) and the user
/// did not cancel it.
pub fn autoplay_eligible(
    settings_enabled: bool,
    has_trigger: bool,
    candidate: bool,
    cancelled: bool,
) -> bool {
    settings_enabled && has_trigger && candidate && !cancelled
}

/// The keys that can act on the next-episode button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NextKey {
    Escape,
    Enter,
}

/// What a key does to the next-episode button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptKeyAction {
    Cancel,
    PlayNow,
}

/// Only a fresh, unmodified Escape or Enter acts on the next-episode button. Escape cancels even
/// with a control focused; Enter plays only when no control has the focus. `modified`: Ctrl, Alt,
/// Shift or the system key is down.
pub fn next_prompt_key(
    key: Option<NextKey>,
    modified: bool,
    repeat: bool,
    has_focus: bool,
    prompt_active: bool,
) -> Option<PromptKeyAction> {
    if !prompt_active || repeat || modified {
        return None;
    }
    match key? {
        NextKey::Escape => Some(PromptKeyAction::Cancel),
        NextKey::Enter if !has_focus => Some(PromptKeyAction::PlayNow),
        NextKey::Enter => None,
    }
}

#[cfg(test)]
mod tests;
