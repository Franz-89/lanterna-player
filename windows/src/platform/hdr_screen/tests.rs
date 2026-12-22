use super::*;
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromWindow};
use windows::Win32::UI::WindowsAndMessaging::GetDesktopWindow;

fn reading(hdr_on: bool, max_luminance: f32, sdr_white_level: Option<u32>) -> Reading {
    Reading {
        hdr_on,
        max_luminance,
        sdr_white_level,
    }
}

#[test]
fn a_monitor_in_hdr_gives_its_peak_and_its_sdr_white() {
    // 2000 is 160 nits, the setting at 50 on the slider of Windows 11.
    let screen = decide(&reading(true, 1000.0, Some(2000))).unwrap();
    assert_eq!((screen.white_nits, screen.peak_nits), (160.0, 1000.0));
    let default_white = decide(&reading(true, 600.0, Some(1000))).unwrap();
    assert_eq!(default_white.white_nits, 80.0);
}

#[test]
fn without_a_level_white_is_80_nits() {
    assert_eq!(
        decide(&reading(true, 600.0, None)).unwrap().white_nits,
        80.0
    );
    assert_eq!(
        decide(&reading(true, 600.0, Some(0))).unwrap().white_nits,
        80.0
    );
}

#[test]
fn a_monitor_that_is_not_in_hdr_or_gives_no_luminance_gives_no_screen() {
    assert!(decide(&reading(false, 1000.0, Some(1000))).is_none());
    for luminance in [0.0, -5.0, f32::NAN, f32::INFINITY] {
        assert!(
            decide(&reading(true, luminance, Some(1000))).is_none(),
            "{luminance}"
        );
    }
}

/// Reads the primary monitor as it is now (nothing is changed) and says how long it took.
#[test]
#[ignore = "reads this PC's monitor"]
fn the_primary_monitor_as_the_system_reports_it() {
    let monitor = unsafe { MonitorFromWindow(GetDesktopWindow(), MONITOR_DEFAULTTOPRIMARY) };
    let began = std::time::Instant::now();
    let raw = unsafe { read(monitor) };
    let elapsed = began.elapsed();
    eprintln!("reading {raw:?} in {elapsed:?}");
    let began = std::time::Instant::now();
    let screen = measure(monitor);
    eprintln!("screen {screen:?} in {:?}", began.elapsed());
    assert!(raw.is_some());
}
