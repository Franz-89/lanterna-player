//! Colours and stylesheet. Values are shared with the Windows and macOS apps.

/// Window and video surface background: black from the very first frame, so nothing flashes.
pub const WINDOW_BG: &str = "#000000";

/// Application stylesheet, loaded for the whole display before the first window exists.
pub fn stylesheet() -> String {
    format!(
        "window.lanterna, .lanterna-surface {{ background-color: {WINDOW_BG}; }}\n\
         headerbar.lanterna-header {{ background: transparent; box-shadow: none; border: none; }}\n"
    )
}
