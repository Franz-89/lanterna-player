//! Routing the media keys to the cast while a TV plays.

// ---------------------------------------------------------------------------------------------
// Media keys while casting
// ---------------------------------------------------------------------------------------------

/// What a media-key request (MPRIS) asks of the player.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MediaKey {
    Play,
    Pause,
    PlayPause,
    Stop,
    /// Jump by this many seconds.
    SeekBy(f64),
    /// Jump to this position.
    SeekTo(f64),
    Next,
    Previous,
}

pub(super) type Remote = std::rc::Rc<dyn Fn(MediaKey) -> bool>;

thread_local! {
    /// The window's answer to media keys: true when it took the key (the TV is the player).
    pub(crate) static REMOTE: std::cell::RefCell<Option<Remote>> = const { std::cell::RefCell::new(None) };
}

/// Sets how the window handles media keys while casting (call on the main thread, once).
pub fn set_remote(handler: impl Fn(MediaKey) -> bool + 'static) {
    REMOTE.with(|r| *r.borrow_mut() = Some(std::rc::Rc::new(handler)));
}

/// Offers a media key to the cast mode. True when it was handled (the caller does nothing more);
/// false when not casting, or when the key is not one the TV takes (next and previous).
pub fn route_media_key(key: MediaKey) -> bool {
    let handler = REMOTE.with(|r| r.borrow().clone());
    handler.is_some_and(|h| h(key))
}
