use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use super::*;

/// A host whose small font is 7 points wide and 16 tall, which counts the wake-ups.
#[derive(Default)]
struct Host {
    woken: AtomicUsize,
}

impl ConvertHost for Host {
    fn note_height(&self, text: String, width: f64) -> f64 {
        let lines = (text.chars().count() as f64 * 7.0 / width.max(7.0)).ceil();
        16.0 * lines.max(1.0)
    }

    fn changed(&self) {
        self.woken.fetch_add(1, Ordering::SeqCst);
    }
}

/// A converter with no `ffmpeg` and no libmpv: files are listed and nothing is offered.
struct Bench {
    dir: tempfile::TempDir,
    host: Arc<Host>,
    converter: Arc<Converter>,
}

fn settings() -> Settings {
    lc::Settings::default().into()
}

impl Bench {
    fn new(settings: Settings) -> Bench {
        Bench::with_tools("no-libmpv".to_owned(), None, settings)
    }

    /// A converter with the libmpv at `mpv` and this `ffmpeg`.
    fn with_tools(mpv: String, ffmpeg: Option<String>, settings: Settings) -> Bench {
        let dir = tempfile::tempdir().expect("a folder");
        let host = Arc::new(Host::default());
        let converter = Converter::new(
            mpv,
            ffmpeg,
            path_string(dir.path()),
            settings,
            Arc::clone(&host) as Arc<dyn ConvertHost>,
        );
        Bench {
            dir,
            host,
            converter,
        }
    }

    fn file(&self, name: &str) -> String {
        let path = self.dir.path().join(name);
        std::fs::write(&path, b"x").expect("a file");
        path_string(&path)
    }

    fn scene(&self) -> ConvertScene {
        self.converter.scene().expect("the panel is open")
    }

    /// Polls until the panel shows what `wanted` asks.
    fn until(&self, wanted: impl Fn(&ConvertScene) -> bool) -> ConvertScene {
        let started = Instant::now();
        loop {
            self.converter.poll();
            let scene = self.scene();
            if wanted(&scene) {
                return scene;
            }
            assert!(started.elapsed() < Duration::from_secs(30), "{scene:#?}");
            thread::sleep(Duration::from_millis(5));
        }
    }
}

fn part<'a>(scene: &'a ConvertScene, id: &str) -> Option<&'a ConvertScenePart> {
    scene.parts.iter().find(|p| p.id == id)
}

fn middle(part: &ConvertScenePart) -> (f64, f64) {
    let r = part.rect;
    (r.x + r.width / 2.0, r.y + r.height / 2.0)
}

const CLOSE: &str = "part Close";
const ADD_FILES: &str = "part AddFiles";

#[test]
fn there_is_no_panel_until_it_is_opened() {
    let bench = Bench::new(settings());
    assert!(bench.converter.scene().is_none());
    assert!(!bench.converter.key(ConvertKey::Tab, false).taken);
    bench.converter.open(None, 700.0, false);
    assert!(part(&bench.scene(), CLOSE).is_some());
    bench.converter.close();
    assert!(bench.converter.scene().is_none());
}

#[test]
fn a_thread_of_the_session_wakes_the_app() {
    let bench = Bench::new(settings());
    let started = Instant::now();
    while bench.host.woken.load(Ordering::SeqCst) == 0 {
        assert!(started.elapsed() < Duration::from_secs(30));
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(bench.converter.wake_wait(), None);
    assert!(bench.converter.poll().is_empty());
    let wait = bench.converter.wake_wait();
    assert!(wait.is_none_or(|secs| secs <= 0.016), "{wait:?}");
}

#[test]
fn every_part_and_block_is_in_the_reading_order_under_its_own_id() {
    let bench = Bench::new(settings());
    bench
        .converter
        .open(Some(bench.file("song.m4a")), 700.0, false);
    let scene = bench.until(|scene| scene.blocks.iter().any(|b| b.id.contains("Group(Audio)")));
    let mut ids: Vec<&String> = scene
        .parts
        .iter()
        .map(|p| &p.id)
        .chain(scene.blocks.iter().map(|b| &b.id))
        .collect();
    let mut order: Vec<&String> = scene.order.iter().collect();
    assert_eq!(order[0], CLOSE);
    ids.sort();
    order.sort();
    assert_eq!(ids, order);
    let count = ids.len();
    ids.dedup();
    assert_eq!(ids.len(), count);
}

#[test]
fn a_click_is_a_press_and_a_release_on_the_same_part() {
    let bench = Bench::new(settings());
    bench.converter.open(None, 700.0, false);
    let scene = bench.scene();
    let (x, y) = middle(part(&scene, ADD_FILES).unwrap());
    assert!(bench.converter.pointer_move(x, y, true));
    assert!(part(&bench.scene(), ADD_FILES).unwrap().hovered);
    bench.converter.pointer_down(x, y);
    assert!(part(&bench.scene(), ADD_FILES).unwrap().pressed);
    assert_eq!(bench.converter.pointer_up(x, y + 500.0), None);
    bench.converter.pointer_down(x, y);
    assert_eq!(
        bench.converter.pointer_up(x, y),
        Some(ConvertAction::AddFiles)
    );
}

#[test]
fn return_and_space_are_the_players_until_the_keyboard_shows_the_focus() {
    let bench = Bench::new(settings());
    bench.converter.open(None, 700.0, false);
    assert!(!bench.converter.key(ConvertKey::Activate, false).taken);
    assert_eq!(bench.scene().focus, None);
    assert!(bench.converter.key(ConvertKey::Tab, false).taken);
    assert!(bench.scene().focus.is_some());
    assert!(bench.converter.focus_part(ADD_FILES.to_owned()));
    let held = bench.converter.key(ConvertKey::Activate, true);
    assert_eq!((held.taken, held.action), (true, None));
    let pressed = bench.converter.key(ConvertKey::Activate, false);
    assert_eq!(pressed.action, Some(ConvertAction::AddFiles));
    let escape = bench.converter.key(ConvertKey::Escape, false);
    assert_eq!(escape.action, Some(ConvertAction::Close));
}

#[test]
fn a_screen_reader_presses_a_part_by_its_id() {
    let bench = Bench::new(settings());
    bench.converter.open(None, 700.0, false);
    let close = bench.converter.press(CLOSE.to_owned());
    assert_eq!(
        (close.taken, close.action),
        (true, Some(ConvertAction::Close))
    );
    assert!(!bench.converter.press("part Gone".to_owned()).taken);
}

const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0x00,
    0x00, 0x03, 0x01, 0x01, 0x00, 0xc9, 0xfe, 0x92, 0xef, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e,
    0x44, 0xae, 0x42, 0x60, 0x82,
];

/// The libmpv and the `ffmpeg` of this computer, when it has both.
fn tools() -> Option<(String, String)> {
    let tool = |variable: &str, usual: &str| {
        let path = std::env::var(variable).unwrap_or_else(|_| usual.to_owned());
        let there = Path::new(&path).exists();
        if !there {
            eprintln!("skipping: nothing at {path} (set {variable})");
        }
        there.then_some(path)
    };
    let mpv = tool("LANTERNA_MPV_DLL", "/opt/homebrew/lib/libmpv.2.dylib");
    let ffmpeg = tool("LANTERNA_TEST_FFMPEG", "/opt/homebrew/bin/ffmpeg");
    mpv.zip(ffmpeg)
}

/// The parts of the size have ids of their own, and a size pressed is kept.
#[test]
fn a_size_pressed_is_chosen_and_kept() {
    let Some((mpv, ffmpeg)) = tools() else {
        return;
    };
    let bench = Bench::with_tools(mpv, Some(ffmpeg), settings());
    let picture = bench.file("photo.png");
    // A picture of one pixel.
    std::fs::write(&picture, PNG).expect("a picture");
    bench.converter.open(Some(picture), 700.0, false);
    bench.until(|scene| part(scene, "part Size(Picture, 0)").is_some());
    assert!(
        bench
            .converter
            .press("part Size(Picture, 4)".to_owned())
            .taken
    );
    let larger = "part SizeStep(Picture, true)";
    assert!(bench.converter.focus_part(larger.to_owned()));
    assert!(bench.converter.press(larger.to_owned()).taken);
    let scene = bench.scene();
    assert_eq!(scene.focus, None);
    assert!(part(&scene, "part SizeStep(Picture, false)").is_some());
    let longest = |b: &ConvertSceneBlock| b.id == "block SizeLongest(Picture)";
    assert!(scene.blocks.iter().any(longest));
    let kept = bench.converter.keep(settings());
    assert_eq!(kept.convert_picture_size, "custom:1920");
    assert_eq!(kept.convert_video_size, "original");
}

/// No texts are handed over here: the warning reads as its id.
#[test]
fn a_folder_that_is_gone_is_said_once_each_time_the_panel_shows_it() {
    let Some((mpv, ffmpeg)) = tools() else {
        return;
    };
    let mut kept = settings();
    kept.convert_folder = Some("/music/gone".to_owned());
    let bench = Bench::with_tools(mpv, Some(ffmpeg), kept);
    let picture = bench.file("photo.png");
    std::fs::write(&picture, PNG).expect("a picture");
    bench.converter.open(Some(picture), 700.0, false);
    bench.until(|scene| part(scene, "part Convert").is_some_and(|part| part.enabled));
    assert_eq!(bench.converter.said(), Vec::<String>::new());
    assert!(bench.converter.press("part Convert".to_owned()).taken);
    let refused = |b: &ConvertSceneBlock| b.id == "block CannotWrite";
    bench.until(|scene| scene.blocks.iter().any(refused));
    let nothing = Vec::<String>::new();
    for _ in 0..2 {
        assert_eq!(bench.converter.said(), ["convert_cannot_write"]);
        bench.converter.hear(None);
        assert_eq!(bench.converter.said(), nothing);
        bench.converter.close();
        bench.converter.open(None, 700.0, false);
    }
}

#[test]
fn every_saved_choice_reaches_the_session_and_comes_back() {
    let mut kept = settings();
    kept.convert_audio = "wav:small".to_owned();
    kept.convert_picture = "png:medium".to_owned();
    kept.convert_video = "mkv:small".to_owned();
    kept.convert_picture_size = "1080p".to_owned();
    kept.convert_video_size = "custom:800".to_owned();
    kept.convert_folder = Some("/music/out".to_owned());
    let bench = Bench::new(kept.clone());
    let back = bench.converter.keep(kept.clone());
    assert_eq!(back, kept);
    // What the session holds wins over settings that say otherwise.
    let other = bench.converter.keep(settings());
    assert_eq!(other.convert_folder, kept.convert_folder);
    bench.converter.set_folder("/music/new".to_owned());
    let back = bench.converter.keep(kept.clone());
    assert_eq!(back.convert_folder.as_deref(), Some("/music/new"));
    assert_eq!(
        (
            &back.convert_audio,
            &back.convert_picture,
            &back.convert_video
        ),
        (
            &kept.convert_audio,
            &kept.convert_picture,
            &kept.convert_video
        )
    );
    assert_eq!(
        (&back.convert_picture_size, &back.convert_video_size),
        (&kept.convert_picture_size, &kept.convert_video_size)
    );
}

#[test]
fn the_chosen_folder_is_cut_in_its_middle_and_the_picker_starts_there() {
    let long = format!("/music/{}/the-folder", "deeper/".repeat(20));
    let mut kept = settings();
    kept.convert_folder = Some(long.clone());
    let bench = Bench::new(kept);
    bench.converter.open(None, 700.0, false);
    let scene = bench.scene();
    let folder = scene
        .blocks
        .iter()
        .find(|b| b.kind == ConvertBlockKind::Path)
        .expect("the folder");
    assert_eq!(folder.text, long);
    assert!(folder.shown.contains('…') && folder.shown.ends_with("/the-folder"));
    let pressed = bench.converter.press("part ChooseFolder".to_owned());
    assert_eq!(
        pressed.action,
        Some(ConvertAction::ChooseFolder { start: Some(long) })
    );
}

#[test]
fn the_panel_takes_songs_and_not_subtitles() {
    let bench = Bench::new(settings());
    let converter = &bench.converter;
    assert!(converter.takes(vec![bench.file("a.m4a")]));
    assert!(!converter.takes(vec![bench.file("a.srt")]));
}

#[test]
fn nothing_works_after_the_shutdown() {
    let bench = Bench::new(settings());
    bench.converter.open(None, 700.0, false);
    bench.converter.shutdown();
    assert!(bench.converter.scene().is_none());
    assert!(!bench.converter.busy() && !bench.converter.running());
    assert!(bench.converter.poll().is_empty());
    bench.converter.open(None, 700.0, false);
    assert!(bench.converter.scene().is_none());
}
