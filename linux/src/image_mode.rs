//! Pictures: the zoom, the drag that moves an enlarged picture, the slideshow and the turning of
//! the picture. The rules of zoom, fit and timing live in the core; this is the part that turns
//! gestures and keys into calls to it and shows what it answers (mirrors
//! `windows/src/image_mode`).

pub(crate) mod ui;
