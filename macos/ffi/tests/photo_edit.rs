//! The photo editor as Swift uses it: a real session through the panel object, with the app's part played here. Skipped
//! when libmpv is missing. The photo is a copy in a temporary folder.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use lanterna_ffi::*;

fn mpv_path() -> Option<String> {
    let p = std::env::var("LANTERNA_MPV_DLL")
        .unwrap_or_else(|_| "/opt/homebrew/lib/libmpv.2.dylib".into());
    if Path::new(&p).exists() {
        Some(p)
    } else {
        eprintln!("skipping: libmpv not found at {p} (set LANTERNA_MPV_DLL)");
        None
    }
}

/// What reached the app, for the thread of the test to act on.
#[derive(Default)]
struct Happened {
    loaded: bool,
    ready: bool,
    saved: Option<EditSaveEnd>,
    requests: bool,
    news: bool,
}

#[derive(Default)]
struct App {
    happened: Mutex<Happened>,
    cv: Condvar,
}

impl App {
    fn note(&self, change: impl FnOnce(&mut Happened)) {
        change(&mut self.happened.lock().unwrap());
        self.cv.notify_all();
    }

    fn wait(&self, what: &str, mut done: impl FnMut(&mut Happened) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut happened = self.happened.lock().unwrap();
        while !done(&mut happened) {
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "timed out waiting for {what}");
            happened = self.cv.wait_timeout(happened, left).unwrap().0;
        }
    }

    /// Does what the app does when the editor asks for it, until `done`.
    fn drive(&self, editor: &PhotoEditor, what: &str, done: impl Fn(&EditorView) -> bool) {
        while !done(&editor.view()) {
            let (mut requests, mut news) = (false, false);
            self.wait(what, |h| {
                requests = std::mem::take(&mut h.requests);
                news = std::mem::take(&mut h.news);
                requests || news
            });
            if requests {
                editor.run_requests();
            }
            if news {
                editor.take_news();
            }
        }
    }
}

struct Listener(Arc<App>);

impl PlayerListener for Listener {
    fn on_state_changed(&self, _: PlaybackState) {}
    fn on_file_loaded(&self, _: MediaInfo) {
        self.0.note(|h| h.loaded = true);
    }
    fn on_end_of_file(&self, _: EndReason) {}
    fn on_error(&self, message: String) {
        panic!("{message}");
    }
    fn on_address_error(&self, _: String) {}
    fn on_playback_restarted(&self) {}
    fn on_file_skipped(&self, _: String) {}
    fn on_slow_playback(&self) {}
    fn on_log_colors_unavailable(&self, _: String, _: String) {}
    fn on_hdr_picture_changed(&self, _: bool) {}
    fn on_picture_rotation_saved(&self, _: bool) {}
    fn on_file_preparing(&self, _: bool) {}
    fn on_model_refused(&self, _: Option<String>) {}
    fn on_edit_ready(&self, failure: Option<Arc<EditFailure>>) {
        assert!(failure.is_none(), "{failure:?}");
        self.0.note(|h| h.ready = true);
    }
    fn on_edit_saved(&self, end: EditSaveEnd) {
        self.0.note(|h| h.saved = Some(end));
    }
    fn on_edit_ended(&self, _: EditEnd) {}
    fn on_tracks_changed(&self, _: Vec<Track>) {}
    fn on_projection_changed(&self, _: Projection) {}
}

struct Host(Arc<App>);

impl PhotoEditorHost for Host {
    fn note_height(&self, _: String, _: f64) -> f64 {
        30.0
    }
    fn on_requests(&self) {
        self.0.note(|h| h.requests = true);
    }
    fn on_news(&self) {
        self.0.note(|h| h.news = true);
    }
}

/// The player with a copy of a small photo open.
fn open_photo(mpv: String, dir: &Path) -> (Arc<App>, Arc<Player>) {
    let photo = dir.join("photo.jpg");
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../core/tests/fixtures/image/motion-still.jpg");
    std::fs::copy(fixture, &photo).unwrap();
    let data = dir.join("data").to_string_lossy().into_owned();
    let settings = load_settings(data.clone(), None).unwrap();
    let app = Arc::new(App::default());
    let options = [("ao", "null"), ("vo", "null")].map(|(key, value)| MpvOption {
        key: key.into(),
        value: value.into(),
    });
    let listener = Arc::new(Listener(Arc::clone(&app)));
    let player = Player::new(mpv, data, false, options.into(), settings, listener, None).unwrap();
    player.open(photo.to_string_lossy().into_owned()).unwrap();
    app.wait("the photo", |h| h.loaded);
    (app, player)
}

fn begin(app: &Arc<App>, player: &Player) -> Arc<PhotoEditor> {
    let begun = match player.begin_photo_edit() {
        EditBegin::Begun { edit } => edit,
        EditBegin::Refused { failure } => panic!("refused: {failure:?}"),
    };
    PhotoEditor::new(begun, Arc::new(Host(Arc::clone(app))), 800.0)
}

/// The part a named kind of which `find` picks.
fn part(view: &EditorView, find: impl Fn(&EditorPart) -> bool) -> EditorPart {
    view.parts
        .iter()
        .find(|p| find(p))
        .cloned()
        .expect("the part is there")
}

fn icon(view: &EditorView, wanted: EditorIcon) -> EditorPart {
    part(view, |p| match p.kind {
        EditorPartKind::Tab { icon, .. } => icon == wanted,
        EditorPartKind::Button { icon, .. } | EditorPartKind::Toggle { icon, .. } => {
            icon == Some(wanted)
        }
        _ => false,
    })
}

fn first_slider(view: &EditorView) -> (EditorPart, EditorRange) {
    let slider = part(view, |p| matches!(p.kind, EditorPartKind::Slider { .. }));
    let EditorPartKind::Slider { range, .. } = slider.kind else {
        unreachable!()
    };
    (slider, range)
}

#[test]
fn a_photo_is_changed_undone_and_saved_as_a_copy() {
    let Some(mpv) = mpv_path() else { return };
    let dir = tempfile::tempdir().unwrap();
    let (app, player) = open_photo(mpv, dir.path());
    let editor = begin(&app, &player);
    app.wait("the picture to be read", |h| h.ready);
    editor.picture_read();

    let (slider, range) = first_slider(&editor.view());
    assert!(editor.set_value(slider.id, range.max / 2.0));
    app.drive(&editor, "the change", |v| icon(v, EditorIcon::Undo).enabled);
    assert_eq!(first_slider(&editor.view()).1.value, range.max / 2.0);

    assert!(editor.press(icon(&editor.view(), EditorIcon::Undo).id));
    app.drive(&editor, "the step back", |v| {
        first_slider(v).1.value == range.value
    });
    assert!(editor.press(icon(&editor.view(), EditorIcon::Redo).id));
    app.drive(&editor, "the step again", |v| {
        first_slider(v).1.value == range.max / 2.0
    });

    // The histogram comes with the curves.
    assert!(editor.press(icon(&editor.view(), EditorIcon::Curves).id));
    app.drive(&editor, "the histogram", |v| {
        v.parts.iter().any(
            |p| matches!(&p.kind, EditorPartKind::Graph { graph } if !graph.histogram.is_empty()),
        )
    });

    // Leaving with a change asks first; saving a copy there closes the editor.
    editor.request_close();
    let view = editor.view();
    assert!(view.leaving && !view.closed);
    let save = part(&view, |p| {
        matches!(p.kind, EditorPartKind::Button { primary: true, .. })
    });
    assert!(editor.press(save.id));
    let mut path = None;
    app.wait("the requests", |h| std::mem::take(&mut h.requests));
    editor.run_requests();
    app.wait("the save", |h| match h.saved.take() {
        Some(EditSaveEnd::Saved { path: saved }) => {
            path = Some(saved);
            true
        }
        Some(EditSaveEnd::Failed { failure }) => panic!("{failure:?}"),
        None => false,
    });
    let path = PathBuf::from(path.unwrap());
    assert_eq!(path.parent(), Some(dir.path()));
    assert!(path.exists() && !path.ends_with("photo.jpg"));
    editor.save_ended(None);
    app.drive(&editor, "the end", |v| v.closed);
    // The session ends with the last request.
    editor.run_requests();
    assert!(matches!(player.begin_photo_edit(), EditBegin::Begun { .. }));
    player.end_photo_edit().unwrap();
    player.shutdown();
}

#[test]
fn no_pass_is_there_for_a_player_that_draws_by_itself() {
    let Some(mpv) = mpv_path() else { return };
    let dir = tempfile::tempdir().unwrap();
    let (app, player) = open_photo(mpv, dir.path());
    let source = EditPassSource::new();
    assert_eq!(source.pass(Arc::clone(&player), 640, 400), None);
    let editor = begin(&app, &player);
    assert_eq!(source.pass(Arc::clone(&player), 640, 400), None);
    editor.end(true);
    editor.run_requests();
    assert!(editor.view().closed);
    player.shutdown();
}
