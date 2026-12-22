//! Fixtures and helpers shared by the unit tests of several features.

use gtk::prelude::*;
use lanterna_core::{MediaInfo, MediaKind, Projection};
use std::time::Instant;

/// A three-second flat 1920x960 video at `path` with nothing else about it: no title, tracks, chapters or
/// resume position, and no Insta360 flags. Tests change the fields they care about with `..media_info(path)`.
pub(crate) fn media_info(path: &str) -> MediaInfo {
    MediaInfo {
        path: path.into(),
        duration: 3.0,
        title: None,
        kind: MediaKind::Video,
        artist: None,
        album: None,
        video_width: 1920,
        video_height: 960,
        video_rotation: 0,
        tracks: Vec::new(),
        chapters: Vec::new(),
        resume_position: None,
        projection: Projection::flat(),
        insta360_missing_twin: false,
        insta360_missing_lens: false,
        insta360_preview: false,
        image: None,
        model: None,
        loaded_at: Instant::now(),
    }
}

/// Renders `node` with the software renderer and saves it as the PNG file `path` (needs GTK initialised).
pub(crate) fn save_png(node: &gtk::gsk::RenderNode, path: &str) {
    let renderer = gtk::gsk::CairoRenderer::new();
    renderer.realize(None::<&gtk::gdk::Surface>).unwrap();
    renderer
        .render_texture(node, None)
        .save_to_png(path)
        .unwrap();
    renderer.unrealize();
}
