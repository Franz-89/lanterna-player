//! What casting keeps in the application.

use super::*;

pub struct CastState {
    /// The list of TVs and the running cast.
    pub mode: Cast,
    /// Keep the look of ASS subtitles by burning them in (a menu choice, kept for the session).
    pub keep_sub_style: bool,
    /// Held while casting.
    pub sleep: Option<SleepGuard>,
    /// The timers: the periodic search and the debounced re-cast.
    pub search_timer: Option<glib::SourceId>,
    pub recast_timer: Option<glib::SourceId>,
}

impl CastState {
    pub fn new() -> CastState {
        CastState {
            mode: Cast::new(main_loop_sink()),
            keep_sub_style: false,
            sleep: None,
            search_timer: None,
            recast_timer: None,
        }
    }
}
