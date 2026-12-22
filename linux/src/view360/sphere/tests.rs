use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use gtk::prelude::*;
use gtk::{gdk, glib};
use lanterna_core::{
    EndReason, MediaInfo, PlaybackState, PlayerConfig, PlayerListener, ProjectionKind, RenderHost,
};

use super::*;

struct Quiet;

impl PlayerListener for Quiet {
    fn on_state_changed(&self, _: PlaybackState) {}
    fn on_file_loaded(&self, _: MediaInfo) {}
    fn on_end_of_file(&self, _: EndReason) {}
    fn on_error(&self, _: String) {}
}

struct Host(Arc<GlLoader>);

impl RenderHost for Host {
    fn get_proc_address(&self, name: String) -> u64 {
        self.0.address(&name) as u64
    }
    fn on_frame_ready(&self) {}
}

/// A host that counts the redraws it is asked for.
struct Counting(Arc<GlLoader>, Arc<AtomicUsize>);

impl RenderHost for Counting {
    fn get_proc_address(&self, name: String) -> u64 {
        self.0.address(&name) as u64
    }
    fn on_frame_ready(&self) {
        self.1.fetch_add(1, Ordering::SeqCst);
    }
}

/// Plays `file` (a dual fisheye without a fixed level), pauses it and hands the player a
/// continuous level tilted by 20 degrees, as the camera's motion data would: the level the pass
/// draws with is the track's, and the paused picture is drawn again.
fn follow_continuous_level(loader: &Arc<GlLoader>, file: &Path) {
    let data = tempfile::tempdir().unwrap();
    let mut config = PlayerConfig::new(crate::app::startup::libmpv_path(), data.path().into());
    config.render_api = true;
    let player = Player::new(config, Arc::new(Quiet)).expect("libmpv");
    let redraws = Arc::new(AtomicUsize::new(0));
    player
        .attach_gl_renderer(Arc::new(Counting(loader.clone(), redraws.clone())))
        .unwrap();
    player.open(file).unwrap();
    let began = Instant::now();
    while player.projection().kind != ProjectionKind::DualFisheye {
        assert!(
            began.elapsed() < Duration::from_secs(20),
            "{}: not a dual fisheye",
            file.display()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    player.set_paused(true).unwrap();
    assert_eq!(
        player.sphere_view().2,
        None,
        "the sample has no fixed level"
    );
    let before = redraws.load(Ordering::SeqCst);
    let (s, c) = 20f64.to_radians().sin_cos();
    let up = [s, c, 0.0];
    let track =
        lanterna_core::video360::horizon::UpTrack::new(0.0, 1.0, vec![up; 5]).expect("track");
    player.simulate_level_track(track);
    assert!(
        redraws.load(Ordering::SeqCst) > before,
        "the paused picture is not drawn again"
    );
    let want = lanterna_core::video360::projection::level_rotation(up).expect("level");
    let got = player.sphere_view().2.expect("the track's level");
    let close = got
        .iter()
        .flatten()
        .zip(want.iter().flatten())
        .all(|(a, b)| (a - b).abs() < 1e-9);
    assert!(close, "{got:?} {want:?}");
    player.detach_renderer();
    player.shutdown();
}

type GenObjects = unsafe extern "system" fn(i32, *mut u32);
type DeleteObjects = unsafe extern "system" fn(i32, *const u32);
type Bind = unsafe extern "system" fn(u32, u32);
type TexImage =
    unsafe extern "system" fn(u32, i32, i32, i32, i32, i32, u32, u32, *const std::ffi::c_void);
type Attach = unsafe extern "system" fn(u32, u32, u32, u32, i32);
type ReadPixels = unsafe extern "system" fn(i32, i32, i32, i32, u32, u32, *mut std::ffi::c_void);

/// A colour framebuffer of `w` x `h` pixels for the pass to draw into: the framebuffer and its
/// texture.
fn target(loader: &GlLoader, (w, h): (i32, i32)) -> (u32, u32) {
    let gen_textures: GenObjects = loader.function("glGenTextures").unwrap();
    let bind_texture: Bind = loader.function("glBindTexture").unwrap();
    let tex_image: TexImage = loader.function("glTexImage2D").unwrap();
    let gen_framebuffers: GenObjects = loader.function("glGenFramebuffers").unwrap();
    let bind_framebuffer: Bind = loader.function("glBindFramebuffer").unwrap();
    let attach: Attach = loader.function("glFramebufferTexture2D").unwrap();
    let (mut texture, mut fbo) = (0, 0);
    // SAFETY: the context is current and every pointer is valid.
    unsafe {
        gen_textures(1, &mut texture);
        bind_texture(TEXTURE_2D, texture);
        tex_image(
            TEXTURE_2D,
            0,
            RGBA8,
            w,
            h,
            0,
            RGBA,
            UNSIGNED_BYTE,
            std::ptr::null(),
        );
        gen_framebuffers(1, &mut fbo);
        bind_framebuffer(FRAMEBUFFER, fbo);
        attach(FRAMEBUFFER, COLOR_ATTACHMENT0, TEXTURE_2D, texture, 0);
    }
    (fbo, texture)
}

const SIZE: (i32, i32) = (960, 540);

/// Plays `file` with the GL render API and draws one of its first frames as the 360 view
/// looking at `yaw`, into `out`, with `lenses` in place of the detected ones when given.
/// Returns the picture, RGBA rows from the top.
fn render_one(
    loader: &Arc<GlLoader>,
    file: &Path,
    yaw: f64,
    level: Rotation,
    lenses: Option<DualFisheye>,
    out: &Path,
) -> Vec<u8> {
    let data = tempfile::tempdir().unwrap();
    let mut config = PlayerConfig::new(crate::app::startup::libmpv_path(), data.path().into());
    config.render_api = true;
    let player = Player::new(config, Arc::new(Quiet)).expect("libmpv");
    player
        .attach_gl_renderer(Arc::new(Host(loader.clone())))
        .unwrap();
    player.open(file).unwrap();
    let mut pass = SpherePass::new(loader).expect("the GL functions of the pass");
    let (fbo, target_texture) = target(loader, SIZE);
    let began = Instant::now();
    let (mut frames, mut shown) = (0, false);
    // Ten draws once a decoded frame has come, so the view change has reached the picture.
    while !(shown && frames >= 10) {
        assert!(
            began.elapsed() < Duration::from_secs(20),
            "{}: no 360 picture",
            file.display()
        );
        std::thread::sleep(Duration::from_millis(20));
        let mut projection = player.projection();
        if projection.kind != ProjectionKind::DualFisheye {
            continue;
        }
        projection.lenses = lenses.or(projection.lenses);
        // Looked at again, and ten more draws, whenever the view is elsewhere: the player can
        // restart the view after the first draw (seen once with the two-track sample).
        let view = player.view();
        if ((view.yaw - yaw + 540.0).rem_euclid(360.0) - 180.0).abs() > 1e-6 {
            player.set_view(yaw, 0.0, view.fov).unwrap();
            frames = 0;
        }
        // Every sample plays as one 1920 x 960 picture (the pair merged, the missing half
        // padded with black).
        let video = (1920, 960);
        shown |= pass
            .render(
                (player.view(), projection, level),
                video,
                fbo as i32,
                SIZE,
                true,
                |fbo, w, h| player.render_frame(fbo, w, h, false),
            )
            .unwrap();
        frames += 1;
    }
    let read: ReadPixels = loader.function("glReadPixels").unwrap();
    let mut pixels = vec![0u8; (SIZE.0 * SIZE.1 * 4) as usize];
    // SAFETY: the context is current, `fbo` is bound by the pass's draw and `pixels` holds
    // the whole picture.
    unsafe {
        read(
            0,
            0,
            SIZE.0,
            SIZE.1,
            RGBA,
            UNSIGNED_BYTE,
            pixels.as_mut_ptr().cast(),
        );
    }
    let delete_framebuffers: DeleteObjects = loader.function("glDeleteFramebuffers").unwrap();
    let delete_textures: DeleteObjects = loader.function("glDeleteTextures").unwrap();
    // SAFETY: the context is current and both objects are this test's.
    unsafe {
        delete_framebuffers(1, &fbo);
        delete_textures(1, &target_texture);
    }
    // Drawn flipped: the first row read back is the top of the view.
    let texture = gdk::MemoryTexture::new(
        SIZE.0,
        SIZE.1,
        gdk::MemoryFormat::R8g8b8a8,
        &glib::Bytes::from_owned(pixels.clone()),
        (SIZE.0 * 4) as usize,
    );
    texture.save_to_png(out).unwrap();
    pass.free();
    player.detach_renderer();
    player.shutdown();
    pixels
}

/// The strongest of red, green and blue at (`x`, `y`), or `'k'` for black.
fn colour_at(pixels: &[u8], x: i32, y: i32) -> char {
    let i = ((y * SIZE.0 + x) * 4) as usize;
    let [r, g, b] = [pixels[i], pixels[i + 1], pixels[i + 2]];
    match r.max(g).max(b) {
        m if m < 24 => 'k',
        m if m == r => 'r',
        m if m == g => 'g',
        _ => 'b',
    }
}

/// Draws the synthetic Insta360 samples (`tools/make-samples.sh`) as 360 views into PNG files
/// in `dir`: the pair of files, the file with two video tracks, the LRV preview and the pair
/// whose second file is missing, each looking forward, backward and at the seam; then the
/// DJI Osmo 360 style file with a real camera's lens calibration, forward and backward. Also
/// checks that a continuous level reaches the pass and redraws a paused picture.
/// Skipped without the samples.
pub fn render_png(dir: &str) {
    let samples = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../samples/insta360");
    if !samples.is_dir() {
        eprintln!("SKIPPED: no samples/insta360 (run tools/make-samples.sh)");
        return;
    }
    // libmpv refuses to start with a locale whose decimal separator is not a dot, and
    // `gtk::init` took the system's (the app sets it before GTK starts, see `main`).
    // SAFETY: called on the test's only GTK thread while no other thread reads the locale.
    unsafe {
        libc::setlocale(libc::LC_NUMERIC, c"C".as_ptr());
    }
    let display = gdk::Display::default().expect("a display");
    let context = display.create_gl_context().expect("a GL context");
    context.realize().expect("a GL context");
    context.make_current();
    let loader = Arc::new(GlLoader::for_current_context());
    let files = [
        ("pair", "VID_20990101_000000_00_001.insv"),
        ("two-tracks", "VID_20990101_000001_00_002.insv"),
        ("lrv", "LRV_20990101_000000_11_001.insv"),
        ("missing-twin", "VID_20990101_000002_00_003.insv"),
    ];
    // The cube faces of the samples' pattern: N red ahead, S blue behind, E green on the
    // right, where the lenses meet. A cell of the grid, clear of lines and letters, on the left
    // and on the right of the view.
    for (name, file) in files {
        for (look, yaw, left, right) in [
            ("front", 0.0, 'r', 'r'),
            ("back", 180.0, 'b', 'b'),
            ("seam", 90.0, 'g', 'g'),
        ] {
            let out = Path::new(dir).join(format!("insv-{name}-{look}.png"));
            let pixels = render_one(&loader, &samples.join(file), yaw, IDENTITY, None, &out);
            // Without the second lens, what it sees is black.
            let (left, right) = match (name, look) {
                ("missing-twin", "back") => ('k', 'k'),
                ("missing-twin", "seam") => (left, 'k'),
                _ => (left, right),
            };
            let got = (colour_at(&pixels, 60, 90), colour_at(&pixels, 900, 90));
            assert_eq!(got, (left, right), "{}", out.display());
        }
    }
    // A camera tilted by 20 degrees about the line of sight, levelled: the same view comes out
    // turned. What is straight ahead stays (red); the turn brings the green east face into the
    // bottom-right corner (not the top-right one), where the unlevelled view is all red.
    let (s, c) = 20f64.to_radians().sin_cos();
    let tilt = [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]];
    let pair = samples.join(files[0].1);
    let plain = render_one(
        &loader,
        &pair,
        0.0,
        IDENTITY,
        None,
        &Path::new(dir).join("insv-pair-front.png"),
    );
    let out = Path::new(dir).join("insv-pair-front-levelled.png");
    let levelled = render_one(&loader, &pair, 0.0, tilt, None, &out);
    let centre = (SIZE.0 / 2, SIZE.1 / 2);
    assert_eq!(
        colour_at(&levelled, centre.0, centre.1),
        'r',
        "{}",
        out.display()
    );
    let (bottom_right, top_right) = ((945, 480), (945, 60));
    assert_eq!(
        colour_at(&plain, bottom_right.0, bottom_right.1),
        'r',
        "insv-pair-front.png"
    );
    assert_eq!(
        (
            colour_at(&levelled, bottom_right.0, bottom_right.1),
            colour_at(&levelled, top_right.0, top_right.1),
        ),
        ('g', 'r'),
        "{}: the levelling turns the view the wrong way",
        out.display()
    );
    follow_continuous_level(&loader, &pair);
    // A DJI Osmo 360 file drawn with its own lens calibration: the real camera's (a theta
    // polynomial per lens, the front lens on the second track), scaled to the sample's
    // 960 x 960 tracks. The sample's first track looks at N (red), so the calibration puts it
    // behind and the second track (S, blue) ahead.
    let dji = DualFisheye::from_dji(&osmo_360_calibration(960.0));
    assert!(dji.lenses.iter().all(|l| l.k != [0.0; 5]), "{dji:?}");
    let osv = samples.join("CAM_20990101000000_0001_D.OSV");
    let mut front = Vec::new();
    for (look, yaw, colour) in [("front", 0.0, 'b'), ("back", 180.0, 'r')] {
        let out = Path::new(dir).join(format!("osv-dji-{look}.png"));
        let pixels = render_one(&loader, &osv, yaw, IDENTITY, Some(dji), &out);
        let got = (colour_at(&pixels, 60, 90), colour_at(&pixels, 900, 90));
        assert_eq!(got, (colour, colour), "{}", out.display());
        if yaw == 0.0 {
            front = pixels;
        }
    }
    // The polynomial is drawn: without it the grid towards the edges of the view moves.
    let mut flat = dji;
    for l in &mut flat.lenses {
        l.k = [0.0; 5];
    }
    let out = Path::new(dir).join("osv-dji-front-without-polynomial.png");
    let without = render_one(&loader, &osv, 0.0, IDENTITY, Some(flat), &out);
    let moved = front
        .as_chunks::<4>()
        .0
        .iter()
        .zip(without.as_chunks::<4>().0)
        .filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 64))
        .count();
    let share = moved as f64 / (SIZE.0 * SIZE.1) as f64;
    assert!(
        share > 0.01,
        "{}: {share:.4} of the pixels moved",
        out.display()
    );
    gdk::GLContext::clear_current();
}

/// The lens calibration of a real DJI Osmo 360 clip (3840 x 3840 per lens), for tracks of
/// `side` x `side` pixels.
fn osmo_360_calibration(side: f64) -> lanterna_core::video360::dji::Calibration {
    let s = side / 3840.0;
    let lens = |fx: f64, cx: f64, cy: f64, k: [f64; 5], (yaw, pitch, roll): (f64, f64, f64)| {
        lanterna_core::video360::dji::LensModel {
            fx: fx * s,
            fy: fx * s,
            cx: cx * s,
            cy: cy * s,
            k,
            width: side,
            height: side,
            yaw,
            pitch,
            roll,
        }
    };
    lanterna_core::video360::dji::Calibration {
        lenses: [
            lens(
                1046.38,
                1920.85,
                1916.73,
                [0.068134, -0.013797, 0.0117944, -0.00733225, 0.00104408],
                (179.546, 90.6169, -1.35563),
            ),
            lens(
                1048.03,
                1910.77,
                1916.24,
                [0.0644356, -0.00886799, 0.00849704, -0.00639127, 0.000955506],
                (-0.522708, 90.5975, 0.403851),
            ),
        ],
    }
}

/// Runs `glslangValidator` (the Khronos reference GLSL front end) on `body` behind the same header
/// `GlSphere::compile` puts in front of it, for the desktop GL and the GLES variant. Returns the
/// validator's messages on failure, `None` when it is not installed.
fn validate_glsl(stage: &str, body: &str, dir: &Path) -> Option<Result<(), String>> {
    let headers = [
        ("gl", "#version 150\n"),
        (
            "es",
            "#version 300 es\nprecision highp float;\nprecision highp int;\nprecision highp sampler2D;\n",
        ),
    ];
    for (name, header) in headers {
        let file = dir.join(format!("{name}.{stage}"));
        std::fs::write(&file, format!("{header}{body}")).unwrap();
        let out = match std::process::Command::new("glslangValidator")
            .arg(&file)
            .output()
        {
            Ok(out) => out,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
            Err(e) => return Some(Err(e.to_string())),
        };
        if !out.status.success() {
            return Some(Err(format!(
                "{name} variant: {}",
                String::from_utf8_lossy(&out.stdout)
            )));
        }
    }
    Some(Ok(()))
}

/// Every GLSL string the sphere pass hands to the GL driver must compile; a Rust keyword or any
/// other slip in the text otherwise only shows at run time, as a 360 video drawn flat. CI installs
/// `glslang` (Fedora) so the check always runs there; locally it is skipped when the tool is absent.
#[test]
fn sphere_shaders_are_valid_glsl() {
    use super::shaders::{FRAGMENT_SOURCE, VERTEX_SOURCE};
    let dir = tempfile::tempdir().unwrap();
    for (stage, body) in [("vert", VERTEX_SOURCE), ("frag", FRAGMENT_SOURCE)] {
        match validate_glsl(stage, body, dir.path()) {
            Some(Ok(())) => {}
            Some(Err(e)) => panic!("{stage} shader does not compile:\n{e}"),
            None if std::env::var_os("CI").is_some() => {
                panic!("glslangValidator is not installed (CI must have it)")
            }
            None => {
                eprintln!("glslangValidator not installed: shader check skipped");
                return;
            }
        }
    }
}

#[test]
fn eac_shader_faces_match_core_geometry() {
    use lanterna_core::video360::gopro::geometry::{EacLayout, Face};
    let l = EacLayout::max_5k();
    let face_fn = super::shaders::FRAGMENT_SOURCE
        .split("EacFace eac_face(")
        .nth(1)
        .and_then(|s| s.split("vec4 eac_tap(").next())
        .expect("eac_face in Linux fragment shader");
    let vec_lit = |v: [f64; 3]| format!("vec3({:.1}, {:.1}, {:.1})", v[0], v[1], v[2]);
    for face in Face::ALL {
        let (a, r, u) = face.frame();
        let (x0, w, seam) = face.slot(&l);
        let strip = format!("{}.0", face.strip());
        let x0_expr = if x0 == 0.0 {
            "0.0"
        } else if (x0 - f64::from(l.core + l.overlap)).abs() < 1e-6 {
            "outer"
        } else {
            "outer + centre"
        };
        let w_expr = if (w - f64::from(l.core + l.overlap)).abs() < 1e-6 {
            "outer"
        } else {
            "centre"
        };
        let expected = format!(
            "EacFace({}, {}, {}, {strip}, {x0_expr}, {w_expr}, {seam})",
            vec_lit(a),
            vec_lit(r),
            vec_lit(u),
        );
        assert!(
            face_fn.contains(&expected),
            "missing {expected} in eac_face:\n{face_fn}"
        );
    }
}

/// The text of the shader function `name` up to the next top-level function, comments included.
fn shader_body<'a>(source: &'a str, name: &str) -> &'a str {
    let start = source
        .find(name)
        .unwrap_or_else(|| panic!("{name} is missing"));
    let rest = &source[start..];
    rest.find("\n}\n").map_or(rest, |end| &rest[..end])
}

/// The picture lookup places the middle of the picture and applies its pose as the core shader
/// does: the same expressions, under the port's uniform names.
#[test]
fn sphere_shader_places_the_picture_and_applies_its_pose_like_core() {
    use super::shaders::FRAGMENT_SOURCE;
    let core = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/shaders/equirect.glsl"),
    )
    .unwrap()
    .replace("\r\n", "\n");
    let port = FRAGMENT_SOURCE
        .replace("uOffH", "eq_off_h")
        .replace("uOffV", "eq_off_v")
        .replace("uCovH", "eq_cov_h")
        .replace("uCovV", "eq_cov_v");
    // The longitude is taken from the middle of the picture and wrapped to (-pi, pi], the latitude
    // too is measured from it.
    for line in [
        "float lon = atan(d.x, d.z) - radians(eq_off_h);",
        "lon -= 2.0 * PI * ceil((lon - PI) / (2.0 * PI));",
        "float lat = asin(clamp(d.y, -1.0, 1.0)) - radians(eq_off_v);",
    ] {
        assert!(
            shader_body(&core, "vec3 to_uv(").contains(line),
            "core: {line}"
        );
        assert!(
            shader_body(&port, "vec3 to_uv(").contains(line),
            "port: {line}"
        );
    }
    // Every ray lookup goes through the pose, the footprint angle stays on the unrotated rays.
    let after = |source: &str, marker: &str| source[source.rfind(marker).unwrap()..].to_owned();
    let (core_main, port_main) = (after(&core, "vec4 hook()"), after(&port, "void main()"));
    for line in [
        "vec3 d0 = level(r0);",
        "dot(r0, ray(pos + vec2(px.x, 0.0), aspect))",
        "dot(r0, ray(pos + vec2(0.0, px.y), aspect))",
        "to_uv(level(ray(pos + o * px, aspect)))",
    ] {
        assert!(core_main.contains(line), "core: {line}");
        assert!(port_main.contains(line), "port: {line}");
    }
    assert!(!port_main.contains("to_uv(ray("), "a lookup skips the pose");
    assert!(port_main.contains("to_uv(d0)"));
}

#[test]
fn the_picture_is_placed_on_the_sphere_only_when_it_is_equirectangular() {
    let mut p = Projection::flat();
    p.kind = ProjectionKind::Equirectangular;
    assert_eq!(picture_offset(&p), (0.0, 0.0), "no offset without a crop");
    p.center_h = -35.5;
    p.center_v = 12.0;
    assert_eq!(picture_offset(&p), (-35.5, 12.0));
    p.center_h = 200.0;
    p.center_v = f64::NAN;
    assert_eq!(picture_offset(&p), (180.0, 0.0), "clamped, or dropped");
    for kind in [
        ProjectionKind::DualFisheye,
        ProjectionKind::Eac,
        ProjectionKind::Flat,
    ] {
        p.kind = kind;
        p.center_h = 40.0;
        p.center_v = 10.0;
        assert_eq!(picture_offset(&p), (0.0, 0.0), "{kind:?}");
    }
}
