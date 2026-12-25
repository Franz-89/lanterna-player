//! What an application does around [`super::controller::Controller`] besides carrying out its
//! actions: following the loads, telling what a report of the player brings that is new, writing
//! the chosen language before anything else and choosing what a screen reader is told.

use crate::panels::transcript::Message;
use crate::settings::Settings;
use crate::transcript::controller::{Action, Input, Media};

/// The load the controller counts by, as it was last told, and whether another file is being
/// opened.
#[derive(Debug, Default)]
pub struct Loads {
    number: u64,
    opening: bool,
}

impl Loads {
    /// Keeps count of `input`, which the controller is being told. True when the panel shows, or
    /// is about to show, another file than before: what was to be chosen there is void.
    pub fn told(&mut self, input: &Input<'_>) -> bool {
        // The next file of a list comes without having been announced.
        let another = match *input {
            Input::Opening { .. } | Input::Closed { .. } => true,
            Input::Loaded { file, .. } => file != self.number,
            _ => false,
        };
        match *input {
            Input::Opening { file } => (self.number, self.opening) = (file, true),
            Input::OpenRefused { loading } => self.opening &= loading,
            Input::Loaded { file, .. } | Input::Closed { file } => {
                (self.number, self.opening) = (file, false);
            }
            _ => {}
        }
        another
    }

    /// The number to tell the loaded file again with, for the controller to take it as the same
    /// one; `None` while another file is being opened.
    pub fn again(&self) -> Option<u64> {
        (!self.opening).then_some(self.number)
    }
}

/// What a report of the player says about the loaded file that the controller has not heard.
#[derive(Debug, PartialEq, Eq)]
pub enum News {
    /// The length became known: the file is told again, as the load of this number.
    Length(u64),
    Stream(u32),
}

/// `media` is what the controller was told; `duration` and `stream` are what the player says now,
/// `same_path` that it says it of the same file, `again` comes from [`Loads::again`].
pub fn news(
    media: &Media,
    duration: f64,
    same_path: bool,
    stream: Option<u32>,
    again: Option<u64>,
) -> Option<News> {
    if media.duration <= 0.0
        && duration > 0.0
        && same_path
        && let Some(number) = again
    {
        return Some(News::Length(number));
    }
    stream
        .filter(|_| stream != media.audio_index)
        .map(News::Stream)
}

/// Writes the language chosen among `actions` into the settings; true when there was one. It comes
/// before anything else of them: the next `Surroundings` of the controller must carry it, or the
/// old language comes back and drops the translation just asked for.
pub fn keep_language(settings: &mut Settings, actions: &[Action]) -> bool {
    let mut kept = false;
    for action in actions {
        if let Action::KeepTranscriptLanguage(code) = action {
            settings.transcript_language = Some(code.clone());
            kept = true;
        }
    }
    kept
}

/// What to tell a screen reader when the panel says `now` and it was last told `said`: the message
/// to announce and what it has been told then. A percent that moves is the same message, and what
/// Copy and Save came to is announced when it shows, not as a state.
pub fn worth_saying(
    said: Option<Message>,
    now: Option<Message>,
) -> (Option<Message>, Option<Message>) {
    let same = |a: Message, b: Message| match (a, b) {
        (Message::Percent(a, _), Message::Percent(b, _)) => a == b,
        (a, b) => a == b,
    };
    match now {
        Some(message) if message.is_notice() => (None, said),
        Some(now) if said.is_some_and(|said| same(said, now)) => (None, Some(now)),
        now => (now, now),
    }
}

#[cfg(test)]
mod tests;
