//! What casting keeps in the application.

use crate::platform::sleep_guard::SleepGuard;
use crate::video::engine::{CoreEvent, Events};
use lanterna_core::cast::session::Cast;
use std::sync::Arc;

pub struct CastState {
    /// The list of TVs and the running cast.
    pub mode: Cast,
    /// Keep the look of ASS subtitles by burning them in (a menu choice, kept for the session).
    pub keep_sub_style: bool,
    /// Held while casting.
    pub sleep: Option<SleepGuard>,
}

impl CastState {
    /// The worker threads report through the application's event queue.
    pub fn new(events: &Arc<Events>) -> CastState {
        let events = Arc::clone(events);
        CastState {
            mode: Cast::new(Arc::new(move |event| events.push(CoreEvent::Cast(event)))),
            keep_sub_style: false,
            sleep: None,
        }
    }
}
