use std::sync::Arc;

use lanterna_core as lc;
use lc::image::save::{EditError, Saved};

use crate::*;

/// Receives player events. Implemented in Swift. Methods run on the player's event thread: keep
/// them short and hop to the main thread.
#[uniffi::export(with_foreign)]
pub trait PlayerListener: Send + Sync {
    fn on_state_changed(&self, state: PlaybackState);
    fn on_file_loaded(&self, info: MediaInfo);
    fn on_end_of_file(&self, reason: EndReason);
    fn on_error(&self, message: String);
    /// A network address could not be played (the connection, the server or the stream failed).
    fn on_address_error(&self, message: String);
    /// A file of a selection could not be opened and the next one is on its way in its place: neither
    /// `on_error` nor `on_end_of_file` is called for it, as playback goes on.
    fn on_file_skipped(&self, message: String);
    /// Playback (re)started after loading or seeking; the first call after `on_file_loaded` means the first frame is on screen.
    fn on_playback_restarted(&self);
    /// The track list of the loaded file changed (a subtitle file was added or removed). Never called
    /// before `on_file_loaded` for the same file.
    fn on_tracks_changed(&self, tracks: Vec<Track>);
    /// The 360 mode of the current file changed after loading (a manual choice, see `Player::set_projection`).
    fn on_projection_changed(&self, projection: Projection);
    /// An Insta360 file plays slowly on this Mac and has no LRV preview to fall back to.
    fn on_slow_playback(&self);
    /// The log colour conversion remembered for the file could not be applied when it opened: the file plays
    /// without it. `file` is the name of the `.cube` file, `reason` says why in English.
    fn on_log_colors_unavailable(&self, file: String, reason: String);
    /// The picture on screen was swapped for its HDR rendering (`true`: BT.2020 PQ now) or for the
    /// photo's own picture (`false`) without a new file loading: read the colours of the picture
    /// (`video-out-params/gamma`) to pick the output. Another file loading starts as the photo's own
    /// picture, with no call.
    fn on_hdr_picture_changed(&self, shown: bool);
    /// The turn of a JPEG photo was written to its file (`true`) or could not be (`false`: read-only,
    /// changed on disk or not safe to change; the view stays turned). The view never reloads for it.
    /// Never called for other formats.
    fn on_picture_rotation_saved(&self, written: bool);
    /// The photo editor read the picture (its automatic values can be asked for from now on), or could not.
    fn on_edit_ready(&self, failure: Option<Arc<EditFailure>>);
    /// A save of the photo editor ended. The editor may be closed by then.
    fn on_edit_saved(&self, end: EditSaveEnd);
    /// The session of the photo editor ended by itself.
    fn on_edit_ended(&self, reason: EditEnd);
    /// A Blender file is being made ready in the background (`true`), or no longer is (it opened, failed, or another file
    /// was opened first). The file that was open stays open and plays meanwhile.
    fn on_file_preparing(&self, preparing: bool);
    /// A 3D model that was being made ready in the background cannot be opened; the file that was open stays. `feature` names
    /// what the model needs that is not supported, and is `nil` for a damaged file.
    fn on_model_refused(&self, feature: Option<String>);
}

/// What the app provides to the OpenGL render API. Implemented in Swift.
#[uniffi::export(with_foreign)]
pub trait RenderHost: Send + Sync {
    /// Address of the OpenGL function `name` (for example via `dlsym`), or 0.
    fn get_proc_address(&self, name: String) -> u64;
    /// A new frame is ready: schedule a redraw. Returns quickly, from an arbitrary thread.
    fn on_frame_ready(&self);
    /// Draws `still` and writes it to `path` as a PNG; whether a complete file is there. Called on the
    /// thread that called `Player::screenshot`, never on the OpenGL thread: wait for that one, and stop
    /// waiting when the renderer is detached.
    fn save_still(&self, still: Still, path: String) -> bool;
}

pub(crate) struct ListenerAdapter(pub(crate) Arc<dyn PlayerListener>);

impl lc::PlayerListener for ListenerAdapter {
    fn on_state_changed(&self, state: lc::PlaybackState) {
        self.0.on_state_changed(state.into());
    }
    fn on_file_loaded(&self, info: lc::MediaInfo) {
        self.0.on_file_loaded(info.into());
    }
    fn on_end_of_file(&self, reason: lc::EndReason) {
        self.0.on_end_of_file(reason.into());
    }
    fn on_error(&self, message: String) {
        self.0.on_error(message);
    }
    fn on_address_error(&self, message: String) {
        self.0.on_address_error(message);
    }
    fn on_file_skipped(&self, message: String) {
        self.0.on_file_skipped(message);
    }
    fn on_playback_restarted(&self) {
        self.0.on_playback_restarted();
    }
    fn on_tracks_changed(&self, tracks: Vec<lc::Track>) {
        self.0
            .on_tracks_changed(tracks.into_iter().map(Into::into).collect());
    }
    fn on_projection_changed(&self, projection: lc::Projection) {
        self.0.on_projection_changed(projection.into());
    }
    fn on_slow_playback(&self) {
        self.0.on_slow_playback();
    }
    fn on_log_colors_unavailable(&self, file: String, reason: String) {
        self.0.on_log_colors_unavailable(file, reason);
    }
    fn on_hdr_picture_changed(&self, shown: bool) {
        self.0.on_hdr_picture_changed(shown);
    }
    fn on_picture_rotation_saved(&self, written: bool) {
        self.0.on_picture_rotation_saved(written);
    }
    fn on_edit_ready(&self, result: Result<(), EditError>) {
        self.0.on_edit_ready(result.err().map(EditFailure::new));
    }
    fn on_edit_saved(&self, result: Result<Saved, EditError>) {
        self.0.on_edit_saved(result.into());
    }
    fn on_edit_ended(&self, reason: lc::EditEnd) {
        self.0.on_edit_ended(reason.into());
    }
    fn on_file_preparing(&self, preparing: bool) {
        self.0.on_file_preparing(preparing);
    }
    fn on_model_refused(&self, feature: Option<String>) {
        self.0.on_model_refused(feature);
    }
}

pub(crate) struct HostAdapter(pub(crate) Arc<dyn RenderHost>);

impl lc::RenderHost for HostAdapter {
    fn get_proc_address(&self, name: String) -> u64 {
        self.0.get_proc_address(name)
    }
    fn on_frame_ready(&self) {
        self.0.on_frame_ready();
    }
    fn save_still(&self, still: lc::Still, path: String) -> bool {
        self.0.save_still(still.into(), path)
    }
}
