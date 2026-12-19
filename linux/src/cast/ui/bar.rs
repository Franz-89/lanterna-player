//! What the bar shows while a TV plays the file.

/// What the bar shows while a TV plays the file.
pub(crate) struct CastBar {
    pub position: f64,
    pub duration: Option<f64>,
    pub paused: bool,
    pub volume: f64,
    pub muted: bool,
}
