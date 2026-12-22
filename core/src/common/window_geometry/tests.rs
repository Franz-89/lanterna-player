use super::*;
use crate::settings::WindowSize;

fn rect(l: i32, t: i32, r: i32, b: i32) -> Rect {
    Rect::new(l.into(), t.into(), r.into(), b.into())
}

fn scaled(
    video: (u32, u32),
    scale: f64,
    available: (i32, i32),
    min: (i32, i32),
    snap: DeviceSnap,
) -> (i32, i32) {
    let s = scaled_size(
        (video.0.into(), video.1.into()),
        scale,
        (available.0.into(), available.1.into()),
        (min.0.into(), min.1.into()),
        snap,
    );
    (s.0 as i32, s.1 as i32)
}

const MIN: (i32, i32) = (480, 270);

#[test]
fn physical_scale_of_each_choice() {
    assert_eq!(physical_scale(WindowSize::Half), Some(0.5));
    assert_eq!(physical_scale(WindowSize::Original), Some(1.0));
    assert_eq!(physical_scale(WindowSize::Double), Some(2.0));
    assert_eq!(physical_scale(WindowSize::Custom), None);
}

// ---- fit to a fraction of the screen (Windows and Linux copies) ----

#[test]
fn fits_video_into_seventy_percent_of_the_screen() {
    // 4K work area, 1080p video: width-limited by height 2080*0.7/1080.
    let (w, h) = fit_fraction_size((1920, 1080), (3840, 2000), 0.7, (720, 405));
    assert_eq!((w, h), (2489, 1400));
    assert!((w as f32 / h as f32 - 16.0 / 9.0).abs() < 0.01);
    // Portrait video is limited by height.
    let (w, h) = fit_fraction_size((1080, 1920), (3840, 2000), 0.7, (720, 405));
    assert!(h <= 1400 && w < h);
}

#[test]
fn small_screens_and_tiny_videos_respect_the_minimum() {
    let (w, h) = fit_fraction_size((160, 90), (3840, 2000), 0.7, (720, 405));
    assert!(w >= 720 && h >= 405);
    let (w, h) = fit_fraction_size((1920, 1080), (800, 500), 0.7, (720, 405));
    assert!(w <= 800 && h <= 500);
}

#[test]
fn fits_a_video_to_seventy_percent() {
    assert_eq!(
        fit_fraction_size((1920, 1080), (1920, 1080), 0.7, MIN),
        (1344, 756)
    );
    // Portrait video: 425 wide would be under the minimum, so it is raised to 480.
    assert_eq!(
        fit_fraction_size((1080, 1920), (1920, 1080), 0.7, MIN),
        (480, 853)
    );
    // Ultra wide video: limited by the width.
    assert_eq!(
        fit_fraction_size((2560, 1080), (1920, 1080), 0.7, MIN),
        (1344, 567)
    );
}

#[test]
fn small_video_is_not_enlarged_beyond_the_screen_share_but_not_below_the_minimum() {
    assert_eq!(
        fit_fraction_size((320, 180), (1920, 1080), 0.7, MIN),
        (1344, 756)
    );
    // A tiny screen: raised to the minimum on the limiting side, then capped by the screen.
    assert_eq!(
        fit_fraction_size((1920, 1080), (600, 340), 0.7, MIN),
        (480, 270)
    );
    assert_eq!(
        fit_fraction_size((1920, 1080), (400, 200), 0.7, MIN),
        (400, 200)
    );
}

// ---- scale choice (Windows, Linux and macOS copies) ----

#[test]
fn scales_video_in_physical_pixels() {
    let none = DeviceSnap::None;
    assert_eq!(
        scaled((1920, 1080), 1.0, (2560, 1400), MIN, none),
        (1920, 1080)
    );
    assert_eq!(
        scaled((1920, 1080), 0.5, (2560, 1400), MIN, none),
        (960, 540)
    );
    assert_eq!(
        scaled((1920, 1080), 2.0, (4000, 2400), MIN, none),
        (3840, 2160)
    );
    assert_eq!(scaled((640, 360), 0.5, (2560, 1400), MIN, none), MIN);
    assert_eq!(scaled((640, 480), 0.5, (2560, 1400), MIN, none), (480, 360));
}

#[test]
fn scaled_video_fits_with_its_aspect_ratio() {
    for snap in [DeviceSnap::None, DeviceSnap::Device(1.0)] {
        assert_eq!(
            scaled((3840, 2160), 1.0, (1920, 1040), MIN, snap),
            (1849, 1040)
        );
        assert_eq!(
            scaled((1920, 1080), 2.0, (1920, 1080), MIN, snap),
            (1920, 1080)
        );
        assert_eq!(
            scaled((1920, 1080), 2.0, (1700, 1040), MIN, snap),
            (1700, 956)
        );
        assert_eq!(scaled((640, 360), 0.5, (400, 250), MIN, snap), (400, 225));
        assert_eq!(scaled((640, 360), 0.5, (2560, 1400), MIN, snap), MIN);
        assert_eq!(scaled((640, 480), 0.5, (2560, 1400), MIN, snap), (480, 360));
    }
}

#[test]
fn fractional_device_scale_snaps_to_whole_device_pixels() {
    // Original on a 200 % screen: 1920 device pixels are 960 logical.
    assert_eq!(
        scaled(
            (1920, 1080),
            0.5,
            (3000, 2000),
            MIN,
            DeviceSnap::Device(2.0)
        ),
        (960, 540)
    );
    // On 150 %, 1600 device pixels: 1067 logical would give 1601, so 1066 is taken.
    let scale = 1.0 / 1.5;
    assert_eq!(
        scaled(
            (1920, 1080),
            scale,
            (3000, 2000),
            MIN,
            DeviceSnap::Device(1.5)
        ),
        (1280, 720)
    );
    assert_eq!(
        scaled(
            (1600, 900),
            scale,
            (3000, 2000),
            MIN,
            DeviceSnap::Device(1.5)
        ),
        (1066, 600)
    );
    assert_eq!(
        scaled(
            (1200, 675),
            scale,
            (3000, 2000),
            MIN,
            DeviceSnap::Device(1.5)
        ),
        (800, 450)
    );
    // Without the snap the nearest whole logical size is taken.
    assert_eq!(
        scaled((1600, 900), scale, (3000, 2000), MIN, DeviceSnap::None),
        (1067, 600)
    );
}

#[test]
fn macos_points_keep_fractions_out_of_the_result() {
    let s = scaled_size(
        (1920.0, 1080.0),
        1.0 / 2.0,
        (1400.5, 800.25),
        (320.0, 200.0),
        DeviceSnap::None,
    );
    assert_eq!(s, (960.0, 540.0));
    // A negative available size counts as none; the video is never smaller than one unit.
    let s = scaled_size((0.0, 0.0), 1.0, (-5.0, 100.0), (0.0, 0.0), DeviceSnap::None);
    assert_eq!(s, (0.0, 0.0));
}

// ---- placement ----

#[test]
fn placement_preserves_the_center_unless_it_hits_a_work_area_edge() {
    let work = rect(-1000, 40, 0, 840);
    let outer = (400.0, 300.0);
    let at = |cx: f64, cy: f64| place_around_center((cx, cy), outer, &work, WholePixels::Truncate);
    assert_eq!(at(-500.0, 440.0), (-700.0, 290.0));
    assert_eq!(at(-950.0, 440.0), (-1000.0, 290.0));
    assert_eq!(at(-50.0, 440.0), (-400.0, 290.0));
    assert_eq!(at(-500.0, 80.0), (-700.0, 40.0));
    assert_eq!(at(-500.0, 800.0), (-700.0, 540.0));
    assert_eq!(at(-950.0, 800.0), (-1000.0, 540.0));
}

#[test]
fn a_window_larger_than_the_area_sticks_to_the_top_left() {
    let work = rect(0, 0, 100, 100);
    assert_eq!(
        place_around_center((50.0, 50.0), (300.0, 300.0), &work, WholePixels::Truncate),
        (0.0, 0.0)
    );
}

#[test]
fn odd_sizes_truncate_on_windows_and_round_on_macos() {
    let work = rect(0, 0, 1000, 800);
    // Windows: 501 / 2 = 250 (integer), so x = 500 - 250.
    assert_eq!(
        place_around_center((500.0, 400.0), (501.0, 301.0), &work, WholePixels::Truncate),
        (250.0, 250.0)
    );
    // macOS: 500 - 250.5 = 249.5, rounded away from zero to 250; y 400 - 150.5 = 249.5 -> 250.
    assert_eq!(
        place_around_center((500.0, 400.0), (501.0, 301.0), &work, WholePixels::Round),
        (250.0, 250.0)
    );
    assert_eq!(
        place_around_center((500.0, 400.0), (500.0, 300.0), &work, WholePixels::Round),
        (250.0, 250.0)
    );
}

#[test]
fn centered_origin_uses_the_free_space_on_each_side() {
    let work = rect(100, 50, 1100, 850);
    assert_eq!(
        centered_origin(&work, (400.0, 300.0), WholePixels::Truncate),
        (400.0, 300.0)
    );
    // Odd free space: integer division drops the half (Windows), points round it (macOS).
    assert_eq!(
        centered_origin(&work, (401.0, 301.0), WholePixels::Truncate),
        (399.0, 299.0)
    );
    assert_eq!(
        centered_origin(&work, (401.0, 301.0), WholePixels::Round),
        (400.0, 300.0)
    );
    // Larger than the area: the free space is negative.
    assert_eq!(
        centered_origin(&work, (1100.0, 800.0), WholePixels::Truncate),
        (50.0, 50.0)
    );
}

// ---- Picture-in-Picture ----

const WINDOWS_PIP: PipLimits = PipLimits {
    precision: Precision::F32,
    min_width: 0.0,
    min_height: 1.0,
    max_height: None,
};
const LINUX_PIP: PipLimits = PipLimits {
    precision: Precision::F32,
    min_width: 240.0,
    min_height: 120.0,
    max_height: None,
};
const MAC_PIP: PipLimits = PipLimits {
    precision: Precision::F64,
    min_width: 0.0,
    min_height: 1.0,
    max_height: None,
};

fn pip(width: f64, aspect: f64, limits: &PipLimits) -> (i32, i32) {
    let s = pip_size(width, aspect, limits);
    (s.0 as i32, s.1 as i32)
}

#[test]
fn windows_pip_scales_with_dpi() {
    // 400 dip at 144 dpi is 600 px wide.
    assert_eq!(pip(600.0, 16.0 / 9.0, &WINDOWS_PIP), (600, 338));
    // Refit at the same width for a new aspect.
    assert_eq!(pip(400.0, 1.0, &WINDOWS_PIP), (400, 400));
}

#[test]
fn pip_is_400_wide_at_the_video_aspect() {
    assert_eq!(pip(400.0, 16.0 / 9.0, &LINUX_PIP), (400, 225));
    assert_eq!(pip(400.0, 4.0 / 3.0, &LINUX_PIP), (400, 300));
    assert_eq!(pip(400.0, 1.0, &LINUX_PIP), (400, 400));
}

#[test]
fn pip_width_never_goes_below_the_minimum() {
    assert_eq!(pip(100.0, 16.0 / 9.0, &LINUX_PIP), (240, 135));
    assert_eq!(pip(240.0, 16.0 / 9.0, &LINUX_PIP), (240, 135));
}

#[test]
fn portrait_pip_is_tall_but_fits_the_screen() {
    assert_eq!(pip(400.0, 9.0 / 16.0, &LINUX_PIP), (400, 711));
    let capped = |max| PipLimits {
        max_height: Some(max),
        ..LINUX_PIP
    };
    assert_eq!(pip(400.0, 9.0 / 16.0, &capped(500.0)), (281, 500));
    // The cap never pushes the width below the minimum.
    assert_eq!(pip(400.0, 9.0 / 16.0, &capped(100.0)).0, 240);
}

#[test]
fn pip_aspect_is_clamped_between_one_to_four_and_four_to_one() {
    assert_eq!(pip_aspect(16.0 / 9.0), 16.0 / 9.0);
    assert_eq!(pip_aspect(1.0), 1.0);
    assert_eq!(pip_aspect(100.0), 4.0);
    assert_eq!(pip_aspect(4.0), 4.0);
    assert_eq!(pip_aspect(0.2), 0.25);
    assert_eq!(pip_aspect(0.25), 0.25);
    assert_eq!(pip_aspect(0.1), 0.25);
}

#[test]
fn unusable_pip_aspects_fall_back_to_sixteen_nine_on_every_platform() {
    for aspect in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(pip_aspect(aspect), 16.0 / 9.0, "{aspect}");
        for limits in [&WINDOWS_PIP, &LINUX_PIP, &MAC_PIP] {
            assert_eq!(
                pip(400.0, aspect, limits).0,
                400.max(limits.min_width as i32)
            );
        }
    }
    assert_eq!(pip(400.0, 0.0, &WINDOWS_PIP), (400, 225));
    assert_eq!(pip(400.0, f64::NAN, &MAC_PIP), (400, 225));
    // The same absurd aspect gives the same shape everywhere.
    assert_eq!(pip(400.0, 100.0, &WINDOWS_PIP), (400, 100));
    assert_eq!(pip(400.0, 100.0, &MAC_PIP), (400, 100));
    assert_eq!(pip(400.0, 100.0, &LINUX_PIP), (400, 120));
    assert_eq!(pip(400.0, 0.05, &WINDOWS_PIP), (400, 1600));
    assert_eq!(pip(400.0, 0.05, &MAC_PIP), (400, 1600));
    let minimum = PipLimits {
        min_width: 240.0,
        ..MAC_PIP
    };
    assert_eq!(pip(240.0, 2.0, &minimum), (240, 120));
}

#[test]
fn pip_anchors_to_the_bottom_right_corner() {
    let work = rect(0, 0, 1920, 1040);
    assert_eq!(
        bottom_right_origin(&work, (400.0, 225.0), 16.0),
        (1504.0, 799.0)
    );
    // Refit: the window's own frame, no margin; the corner stays while the height changes.
    let frame = rect(1504, 799, 1904, 1024);
    assert_eq!(
        bottom_right_origin(&frame, (400.0, 300.0), 0.0),
        (1504.0, 724.0)
    );
}

#[test]
fn the_compact_window_is_at_most_eighty_percent_of_the_screen_height() {
    assert_eq!(pip_max_height(1000.0), 800.0);
    let work = Rect::new(0.0, 0.0, 1440.0, 875.0);
    // A portrait video would be 711 tall at 400 wide: the cap is 700.
    let frame = pip_corner_frame(&work, 9.0 / 16.0, 400.0, 16.0, 240.0);
    assert_eq!(frame.size, (394.0, 700.0));
    // Bottom right corner 16 inside the corner of the work area.
    assert_eq!(
        (frame.origin.0 + frame.size.0, frame.origin.1 + frame.size.1),
        (1424.0, 859.0)
    );
}

#[test]
fn the_first_compact_frame_fits_a_narrow_work_area() {
    let work = Rect::new(0.0, 0.0, 300.0, 800.0);
    let frame = pip_corner_frame(&work, 16.0 / 9.0, 400.0, 16.0, 240.0);
    assert_eq!(frame.size, (268.0, 151.0));
    assert!(frame.origin.0 >= work.left && frame.origin.0 + frame.size.0 <= work.right);
}

#[test]
fn a_refitted_compact_window_keeps_width_and_bottom_right_corner() {
    let work = Rect::new(0.0, 0.0, 1920.0, 1040.0);
    let placed = |x: f64, y: f64, w: f64, h: f64| Placed {
        origin: (x, y),
        size: (w, h),
    };
    let out = pip_refit_frame(
        &placed(1504.0, 799.0, 400.0, 225.0),
        4.0 / 3.0,
        &work,
        240.0,
    );
    assert_eq!((out.origin, out.size), ((1504.0, 724.0), (400.0, 300.0)));
    // A frame that grows past the edge is moved back inside it.
    let out = pip_refit_frame(&placed(1504.0, 900.0, 400.0, 100.0), 1.0, &work, 240.0);
    assert!(out.origin.1 >= 0.0 && out.origin.1 + out.size.1 <= 1040.0);
    // Wider than the screen it moved to: the width follows the screen.
    let out = pip_refit_frame(&placed(0.0, 0.0, 2000.0, 1000.0), 16.0 / 9.0, &work, 240.0);
    assert!(out.size.0 <= 1920.0 && out.origin.0 + out.size.0 <= 1920.0);
}

#[test]
fn fractions_of_an_area_in_points() {
    // Shrink-only: a 1280x720 stand-in shrinks to 90 % of a small area, never grows.
    assert_eq!(
        fit_fraction_exact((1280.0, 720.0), (800.0, 600.0), 0.9, false),
        (720.0, 405.0)
    );
    assert_eq!(
        fit_fraction_exact((640.0, 360.0), (3000.0, 2000.0), 0.9, false),
        (640.0, 360.0)
    );
    // Fit: the largest picture of the video's shape inside the fraction.
    assert_eq!(
        fit_fraction_exact((1920.0, 1080.0), (1440.0, 875.5), 0.7, true),
        (1008.0, 567.0)
    );
    assert_eq!(
        fit_fraction_exact((100.0, 100.0), (400.0, 300.0), 1.0, true),
        (300.0, 300.0)
    );
}

// ---- remembered geometry ----

fn geometry(x: i32, y: i32, width: u32, height: u32) -> WindowGeometry {
    WindowGeometry {
        x,
        y,
        width,
        height,
        maximized: false,
    }
}

const LINUX_RESTORE: RestorePolicy = RestorePolicy {
    min_size: (480, 270),
    max_size: Some((16384, 16384)),
    visibility: Visibility::Ignored,
    fit_into: None,
};
const WINDOWS_RESTORE: RestorePolicy = RestorePolicy {
    min_size: (200, 150),
    max_size: None,
    visibility: Visibility::HalfOnOneScreen,
    fit_into: Some((1920, 1040)),
};
const MAC_RESTORE: RestorePolicy = RestorePolicy {
    min_size: (320, 200),
    max_size: None,
    visibility: Visibility::HalfOnOneScreen,
    fit_into: None,
};

#[test]
fn linux_uses_the_saved_size_when_usable() {
    let saved = WindowGeometry {
        maximized: true,
        ..geometry(0, 0, 800, 450)
    };
    assert_eq!(restore_geometry(&saved, &[], &LINUX_RESTORE), Some(saved));
    // Below the minimum, or absurd: ignored.
    assert_eq!(
        restore_geometry(
            &WindowGeometry {
                width: 479,
                ..saved
            },
            &[],
            &LINUX_RESTORE
        ),
        None
    );
    assert_eq!(
        restore_geometry(
            &WindowGeometry {
                height: 269,
                ..saved
            },
            &[],
            &LINUX_RESTORE
        ),
        None
    );
    assert_eq!(
        restore_geometry(
            &WindowGeometry {
                width: 100_000,
                ..saved
            },
            &[],
            &LINUX_RESTORE
        ),
        None
    );
    assert!(
        restore_geometry(
            &WindowGeometry {
                width: 480,
                height: 270,
                ..saved
            },
            &[],
            &LINUX_RESTORE
        )
        .is_some()
    );
}

#[test]
fn windows_uses_the_shared_half_visible_rule_and_clamps_to_the_work_area() {
    let screens = [rect(0, 0, 1920, 1080)];
    let saved = geometry(100, 100, 1000, 600);
    assert_eq!(
        restore_geometry(&saved, &screens, &WINDOWS_RESTORE),
        Some(saved)
    );
    assert_eq!(
        restore_geometry(&geometry(5000, 100, 1000, 600), &screens, &WINDOWS_RESTORE),
        None
    );
    assert_eq!(
        restore_geometry(&geometry(100, 100, 199, 600), &screens, &WINDOWS_RESTORE),
        None
    );
    assert_eq!(
        restore_geometry(&geometry(100, 100, 1000, 149), &screens, &WINDOWS_RESTORE),
        None
    );
    // Only a corner on the monitor (less than half): ignored, as on macOS.
    assert_eq!(
        restore_geometry(&geometry(1900, 1000, 1000, 600), &screens, &WINDOWS_RESTORE),
        None
    );
    // A window much larger than the monitor is less than half on it: ignored.
    assert!(restore_geometry(&geometry(0, 0, 3000, 2000), &screens, &WINDOWS_RESTORE).is_none());
    // A larger one that is mostly on the monitor is kept, its size cut to the work area.
    let wide =
        restore_geometry(&geometry(-100, 0, 2000, 1000), &screens, &WINDOWS_RESTORE).unwrap();
    assert_eq!((wide.x, wide.width, wide.height), (-100, 1920, 1000));
    // Half on one monitor of several is enough; a third on each of three is not.
    let two = [rect(0, 0, 1920, 1080), rect(1920, 0, 3840, 1080)];
    assert!(restore_geometry(&geometry(1450, 100, 1000, 600), &two, &WINDOWS_RESTORE).is_some());
    let three = [
        rect(0, 0, 1000, 1080),
        rect(1000, 0, 2000, 1080),
        rect(2000, 0, 3000, 1080),
    ];
    assert!(restore_geometry(&geometry(0, 0, 3000, 1000), &three, &WINDOWS_RESTORE).is_none());
    // No monitor found: ignored.
    assert_eq!(restore_geometry(&saved, &[], &WINDOWS_RESTORE), None);
}

#[test]
fn macos_needs_half_the_window_on_one_screen() {
    let screens = [rect(0, 0, 1440, 875), rect(1440, 100, 3360, 1100)];
    let kept = |g: WindowGeometry, s: &[Rect]| restore_geometry(&g, s, &MAC_RESTORE).is_some();
    assert!(kept(geometry(200, 100, 1000, 600), &screens));
    assert!(kept(geometry(1600, 200, 800, 500), &screens));
    assert!(!kept(geometry(1300, 100, 1000, 600), &screens[..1]));
    assert!(!kept(geometry(5000, 100, 800, 600), &screens));
    // Exactly half visible is enough.
    assert!(kept(geometry(940, 100, 1000, 600), &screens[..1]));
    assert!(!kept(geometry(100, 100, 319, 600), &screens));
    assert!(!kept(geometry(100, 100, 600, 199), &screens));
}

const FS: ModeMemory = ModeMemory {
    mode: WindowMode::Fullscreen,
    before: Some(WindowGeometry {
        x: 1,
        y: 1,
        width: 1,
        height: 1,
        maximized: false,
    }),
};

fn memory(mode: WindowMode, width: Option<u32>) -> ModeMemory {
    ModeMemory {
        mode,
        before: width.map(|w| geometry(0, 0, w, 100)),
    }
}

const CURRENT: Option<WindowGeometry> = Some(WindowGeometry {
    x: 9,
    y: 9,
    width: 9,
    height: 9,
    maximized: false,
});

#[test]
fn remembers_audio_first_and_saves_nothing_without_a_video_window() {
    assert_eq!(
        remember_geometry(&[memory(WindowMode::Audio, None)], CURRENT),
        None
    );
    assert_eq!(
        remember_geometry(&[memory(WindowMode::Audio, Some(7))], CURRENT)
            .unwrap()
            .width,
        7
    );
    // Audio wins over the others, also when it has nothing to give.
    let pip = memory(WindowMode::Pip, Some(5));
    assert_eq!(
        remember_geometry(&[pip, memory(WindowMode::Audio, None)], CURRENT),
        None
    );
    assert_eq!(
        remember_geometry(&[pip, memory(WindowMode::Audio, Some(7))], CURRENT)
            .unwrap()
            .width,
        7
    );
}

#[test]
fn remembers_pip_before_fullscreen_before_the_window() {
    let pip = memory(WindowMode::Pip, Some(5));
    assert_eq!(remember_geometry(&[], CURRENT), CURRENT);
    assert_eq!(remember_geometry(&[FS], CURRENT), FS.before);
    // Both active: the order of the list does not matter, Picture-in-Picture wins.
    assert_eq!(remember_geometry(&[pip, FS], CURRENT).unwrap().width, 5);
    assert_eq!(remember_geometry(&[FS, pip], CURRENT).unwrap().width, 5);
    // A mode that knows nothing falls through to the next one, then to the window as it is.
    let unknown_pip = memory(WindowMode::Pip, None);
    assert_eq!(remember_geometry(&[unknown_pip, FS], CURRENT), FS.before);
    assert_eq!(remember_geometry(&[unknown_pip], CURRENT), CURRENT);
    let unknown_fs = ModeMemory {
        mode: WindowMode::Fullscreen,
        before: None,
    };
    assert_eq!(remember_geometry(&[unknown_fs], CURRENT), CURRENT);
}
