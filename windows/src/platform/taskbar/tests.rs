use super::*;

#[test]
fn icons_render_as_light_shapes_with_alpha() {
    for icon in [
        Icon::PlayArrow,
        Icon::Pause,
        Icon::SkipPrevious,
        Icon::SkipNext,
    ] {
        let px = render_icon_pixels(icon, 24).expect("rendering");
        let covered = px.iter().filter(|p| **p >> 24 > 128).count();
        assert!(
            covered > 20 && covered < 24 * 24 / 2,
            "icon {icon:?} covers {covered} pixels"
        );
        assert!(
            px.iter().all(|p| {
                let a = (*p >> 24) as i32;
                let r = ((*p >> 16) & 0xFF) as i32;
                let g = ((*p >> 8) & 0xFF) as i32;
                let b = (*p & 0xFF) as i32;
                r == g && g == b && (r - a).abs() <= 1
            }),
            "premultiplied white pixels"
        );
        let hicon = render_icon(icon, 24).expect("valid HICON");
        // SAFETY: `hicon` is a live icon created right above and destroyed right after inspection.
        unsafe {
            let mut info = ICONINFO::default();
            assert!(windows::Win32::UI::WindowsAndMessaging::GetIconInfo(hicon, &mut info).is_ok());
            assert!(info.fIcon.as_bool());
            assert!(!info.hbmColor.is_invalid());
            assert!(!info.hbmMask.is_invalid());
            let _ = DeleteObject(HGDIOBJ(info.hbmColor.0));
            let _ = DeleteObject(HGDIOBJ(info.hbmMask.0));
            let _ = DestroyIcon(hicon);
        }
    }
}

#[test]
fn alpha_mask_sets_transparent_bits_and_word_pads_rows() {
    // 3x3: top-left transparent, centre opaque, rest transparent -> stride = 2 bytes per row.
    let mut px = vec![0u32; 9];
    px[4] = 0xFFFF_FFFF;
    let mask = alpha_mask_bits(&px, 3);
    assert_eq!(mask.len(), 6);
    assert_eq!(mask[0], 0b1110_0000);
    assert_eq!(mask[2], 0b1010_0000);
    assert_eq!(mask[4], 0b1110_0000);
}

#[test]
fn progress_mapping() {
    assert_eq!(
        progress_for(true, false, false, 30.0, 120.0),
        Progress::Normal(250)
    );
    assert_eq!(
        progress_for(true, true, false, 30.0, 120.0),
        Progress::Paused(250)
    );
    assert_eq!(
        progress_for(true, false, false, 500.0, 120.0),
        Progress::Normal(1000)
    );
    assert_eq!(
        progress_for(true, false, false, -5.0, 120.0),
        Progress::Normal(0)
    );
    assert_eq!(
        progress_for(false, false, false, 30.0, 120.0),
        Progress::None
    );
    assert_eq!(
        progress_for(true, false, true, 120.0, 120.0),
        Progress::None
    );
    assert_eq!(progress_for(true, false, false, 30.0, 0.0), Progress::None);
    assert_eq!(
        progress_for(true, false, false, 30.0, f64::NAN),
        Progress::None
    );
}

#[test]
fn progress_gate_throttles_values_not_states() {
    let t0 = Instant::now();
    let ms = |n| t0 + Duration::from_millis(n);
    let mut g = ProgressGate::default();
    assert_eq!(g.next(Progress::Normal(10), t0), Some(Progress::Normal(10)));
    assert_eq!(g.next(Progress::Normal(10), ms(100)), None, "same value");
    assert_eq!(g.next(Progress::Normal(11), ms(200)), None, "too soon");
    assert_eq!(
        g.next(Progress::Paused(11), ms(210)),
        Some(Progress::Paused(11)),
        "state change is immediate"
    );
    assert_eq!(
        g.next(Progress::Paused(12), ms(600)),
        None,
        "too soon after the last send"
    );
    assert_eq!(
        g.next(Progress::Paused(12), ms(710)),
        Some(Progress::Paused(12))
    );
    assert_eq!(g.next(Progress::None, ms(720)), Some(Progress::None));
    g.reset();
    assert_eq!(
        g.next(Progress::None, ms(730)),
        Some(Progress::None),
        "resent after reset"
    );
}

#[test]
fn tooltips_are_truncated_and_terminated() {
    let t = tip(&"x".repeat(400));
    assert_eq!(t[258], u16::from(b'x'));
    assert_eq!(t[259], 0);
    assert_eq!(tip("ab")[..3], [97, 98, 0]);
}
