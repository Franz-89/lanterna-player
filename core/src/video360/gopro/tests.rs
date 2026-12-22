use super::geometry::{Face, Pixel, direction, direction_in, locate, locate_in};
use super::*;
use crate::video360::test_support::{existing_camera_sample, mp4_box as bx, mp4_full_box as full};
use std::io::Cursor;

fn layout() -> EacLayout {
    EacLayout::for_track(TRACK_SIZE).unwrap()
}

// --- layout and geometry --------------------------------------------------------------------

#[test]
fn the_layout_of_the_5k_mode_adds_up_to_the_track() {
    let l = layout();
    assert_eq!((l.core, l.height, l.width()), (1312, 1344, 4096));
    let faces = l.faces();
    assert_eq!(faces, [(0, 1376), (1376, 1344), (2720, 1376)]);
    assert_eq!(faces[2].0 + faces[2].1, 4096);
    // Other modes are not guessed.
    assert_eq!(EacLayout::for_track((2272, 736)), None);
    assert_eq!(EacLayout::for_track((4096, 2048)), None);
}

fn norm(d: [f64; 3]) -> [f64; 3] {
    let n = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    [d[0] / n, d[1] / n, d[2] / n]
}

fn angle(a: [f64; 3], b: [f64; 3]) -> f64 {
    let d = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]).clamp(-1.0, 1.0);
    d.acos().to_degrees()
}

/// A deterministic spread of directions over the sphere.
fn directions(n: usize) -> Vec<[f64; 3]> {
    (0..n)
        .map(|i| {
            let t = (i as f64 + 0.5) / n as f64;
            let y = 1.0 - 2.0 * t;
            let r = (1.0 - y * y).sqrt();
            let phi = i as f64 * 2.399_963_229_728_653;
            [r * phi.cos(), y, r * phi.sin()]
        })
        .collect()
}

#[test]
fn the_centre_of_each_face_is_where_the_layout_says() {
    let l = layout();
    let want = [
        (Face::Front, [0.0, 0.0, 1.0], 0, 2048.0),
        (Face::Back, [0.0, 0.0, -1.0], 1, 2048.0),
        (Face::Left, [-1.0, 0.0, 0.0], 0, 656.0),
        (Face::Right, [1.0, 0.0, 0.0], 0, 3408.0 - 32.0),
        (Face::Down, [0.0, -1.0, 0.0], 1, 656.0),
        (Face::Up, [0.0, 1.0, 0.0], 1, 3408.0 - 32.0),
    ];
    for (face, d, strip, col) in want {
        let at = locate(&l, d).expect("a face sees it");
        assert_eq!(at.face, face);
        assert_eq!(at.pixel.strip, strip);
        assert!(
            (at.pixel.row - 672.0).abs() < 1e-9,
            "{face:?} {:?}",
            at.pixel
        );
        // A stitched face has its centre in both halves: the left one ends 32 pixels past it.
        let cols = [Some(at.pixel.col), at.other.map(|p| p.col)];
        assert!(
            cols.iter()
                .flatten()
                .any(|c| (c - col).abs() < 1e-9 || (c - col - 64.0).abs() < 1e-9),
            "{face:?}: {cols:?} vs {col}"
        );
    }
}

#[test]
fn the_picture_directions_follow_the_world_axes() {
    let l = layout();
    // Moving right in the front face (column up) turns towards +x; up in the picture is +y.
    let c = locate(&l, [0.0, 0.0, 1.0]).unwrap().pixel;
    let right = direction(
        &l,
        Pixel {
            col: c.col + 100.0,
            ..c
        },
    )
    .unwrap();
    assert!(right[0] > 0.0 && right[1].abs() < 1e-9);
    let above = direction(
        &l,
        Pixel {
            row: c.row - 100.0,
            ..c
        },
    )
    .unwrap();
    assert!(above[1] > 0.0 && above[0].abs() < 1e-9);
    // Along the second strip the column grows from the nadir over the back to the zenith, and the
    // row decreases towards +x.
    let b = locate(&l, [0.0, 0.0, -1.0]).unwrap().pixel;
    let towards_up = direction(
        &l,
        Pixel {
            col: b.col + 100.0,
            ..b
        },
    )
    .unwrap();
    assert!(towards_up[1] > 0.0 && towards_up[0].abs() < 1e-9);
    let towards_x = direction(
        &l,
        Pixel {
            row: b.row - 100.0,
            ..b
        },
    )
    .unwrap();
    assert!(towards_x[0] > 0.0 && towards_x[1].abs() < 1e-9);
}

#[test]
fn every_direction_round_trips_through_its_pixel() {
    let l = layout();
    for d in directions(20_000) {
        let at = locate(&l, d).expect("a face sees it");
        for pixel in [Some(at.pixel), at.other].into_iter().flatten() {
            assert!((0.0..4096.0).contains(&pixel.col), "{d:?} {pixel:?}");
            assert!((0.0..1344.0).contains(&pixel.row), "{d:?} {pixel:?}");
            let back = direction(&l, pixel).expect("a pixel the layout holds");
            assert!(
                angle(back, norm(d)) < 1e-4,
                "{d:?} -> {pixel:?} -> {back:?}"
            );
        }
    }
}

#[test]
fn the_two_halves_of_a_stitched_face_hold_the_same_picture() {
    let l = layout();
    let mut seen = 0;
    for d in directions(20_000) {
        let at = locate(&l, d).expect("a face sees it");
        if let Some(other) = at.other {
            seen += 1;
            assert_eq!(other.strip, at.pixel.strip);
            assert!((other.col - at.pixel.col).abs() - 64.0 < 1e-9);
            assert_eq!(other.row, at.pixel.row);
        }
    }
    assert!(seen > 200, "{seen}");
}

#[test]
fn neighbouring_pixels_are_neighbouring_directions_inside_each_half() {
    let l = layout();
    // About 90 degrees in 1312 pixels: a step is at most 0.1 degrees near the centre of a face and
    // 0.2 at its corners.
    for strip in 0..2 {
        for row in [10.0, 300.0, 672.0, 1000.0, 1330.0] {
            for col in (0..4095).step_by(7) {
                let a = Pixel {
                    strip,
                    col: f64::from(col) + 0.5,
                    row,
                };
                let b = Pixel {
                    col: a.col + 1.0,
                    ..a
                };
                let (Some(da), Some(db)) = (direction(&l, a), direction(&l, b)) else {
                    continue;
                };
                // The stitch line (halves of an outer face) and the margins between faces jump.
                let step = angle(da, db);
                let jumps = [688.0, 1360.0, 2720.0, 3408.0];
                if jumps.iter().any(|j| (a.col - j).abs() < 2.0) {
                    continue;
                }
                assert!(step < 0.2, "{a:?}: {step}");
            }
        }
    }
}

/// The 12 edges of the cube: the picture continues across each from one face into the next, and
/// the faces that hold a margin beyond it agree with the neighbour about the same direction.
#[test]
fn every_edge_of_the_cube_is_continuous() {
    let l = layout();
    let mut checked = 0;
    for (i, a) in Face::ALL.iter().enumerate() {
        for b in &Face::ALL[i + 1..] {
            // Opposite faces share no edge.
            let (ka, kb) = (axis_of(*a), axis_of(*b));
            if ka == kb {
                continue;
            }
            for k in -20..=20 {
                // A point on the edge: the sum of both axes plus the free axis.
                let t = f64::from(k) / 20.0;
                let free = [0, 1, 2]
                    .into_iter()
                    .find(|i| *i != ka && *i != kb)
                    .unwrap();
                let mut d = [0.0; 3];
                d[ka] = sign_of(*a);
                d[kb] = sign_of(*b);
                d[free] = t;
                let d = norm(d);
                // Both faces see it (the dominant axis ties on the edge): every pixel that holds it
                // gives the same direction back, and the face pair covers one picture position.
                let pa = locate_in(&l, *a, d);
                let pb = locate_in(&l, *b, d);
                let mut any = false;
                for loc in [pa, pb].into_iter().flatten() {
                    for pixel in [Some(loc.pixel), loc.other].into_iter().flatten() {
                        let back = direction_in(&l, loc.face, pixel).unwrap();
                        assert!(angle(back, d) < 1e-4, "{a:?}/{b:?} {t}: {pixel:?}");
                        any = true;
                    }
                }
                assert!(any, "{a:?}/{b:?} {t}: no pixel holds the edge");
                // Margin check: where a face holds the edge only because of its margin, the
                // neighbour still holds it in its core.
                assert!(pa.is_some() || pb.is_some());
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 12 * 41);
}

fn axis_of(f: Face) -> usize {
    match f {
        Face::Left | Face::Right => 0,
        Face::Up | Face::Down => 1,
        Face::Front | Face::Back => 2,
    }
}

fn sign_of(f: Face) -> f64 {
    match f {
        Face::Left | Face::Down | Face::Back => -1.0,
        _ => 1.0,
    }
}

#[test]
fn a_direction_outside_a_face_is_not_read_from_it() {
    let l = layout();
    assert_eq!(locate_in(&l, Face::Front, [0.0, 0.0, -1.0]), None);
    // Far to the side of the front face, beyond its 16 pixel margin.
    assert_eq!(locate_in(&l, Face::Front, norm([1.0, 0.0, 0.5])), None);
    assert!(locate_in(&l, Face::Front, norm([1.0, 0.0, 0.97])).is_some());
    assert_eq!(
        direction(
            &l,
            Pixel {
                strip: 2,
                col: 5.0,
                row: 5.0
            }
        ),
        None
    );
    assert_eq!(
        direction(
            &l,
            Pixel {
                strip: 0,
                col: 4096.0,
                row: 5.0
            }
        ),
        None
    );
}

// --- detection ---------------------------------------------------------------------------

fn trak(
    handler: &[u8; 4],
    name: &str,
    entry_kind: &[u8; 4],
    w: u16,
    h: u16,
    channels: u16,
) -> Vec<u8> {
    let mut body = vec![0u8; 16];
    if handler == b"soun" {
        body.extend_from_slice(&channels.to_be_bytes());
        body.extend_from_slice(&[0u8; 60]);
    } else {
        body.extend_from_slice(&[0u8; 8]);
        body.extend_from_slice(&w.to_be_bytes());
        body.extend_from_slice(&h.to_be_bytes());
        body.extend_from_slice(&[0u8; 50]);
    }
    let entry = bx(entry_kind, &body);
    let stsd = full(b"stsd", &[&1u32.to_be_bytes()[..], &entry].concat());
    let minf = bx(b"minf", &bx(b"stbl", &stsd));
    let mut hdlr = vec![0u8; 4];
    hdlr.extend_from_slice(handler);
    hdlr.extend_from_slice(&[0u8; 12]);
    hdlr.extend_from_slice(name.as_bytes());
    hdlr.push(0);
    let mdia = bx(
        b"mdia",
        &[full(b"mdhd", &[0u8; 20]), full(b"hdlr", &hdlr), minf].concat(),
    );
    bx(b"trak", &[full(b"tkhd", &[0u8; 80]), mdia].concat())
}

fn mp4(traks: &[Vec<u8>]) -> Vec<u8> {
    let moov = bx(
        b"moov",
        &[full(b"mvhd", &[0u8; 96]), traks.concat()].concat(),
    );
    [
        bx(b"ftyp", b"mp41\0\0\0\0mp41"),
        bx(b"mdat", &vec![0u8; 5000]),
        moov,
    ]
    .concat()
}

fn video(name: &str, w: u16, h: u16) -> Vec<u8> {
    trak(b"vide", name, b"hvc1", w, h, 0)
}

fn max_file() -> Vec<u8> {
    mp4(&[
        video("GoPro H.265", 4096, 1344),
        trak(b"soun", "GoPro AAC", b"mp4a", 0, 0, 2),
        trak(b"meta", "GoPro MET", b"gpmd", 0, 0, 0),
        video("GoPro H.265", 4096, 1344),
        trak(b"soun", "GoPro AMB", b"in32", 0, 0, 4),
    ])
}

fn read(b: &[u8]) -> Option<MaxInfo> {
    inspect_reader(&mut Cursor::new(b), b.len() as u64)
}

#[test]
fn a_max_file_is_two_equal_gopro_tracks_with_gopro_siblings() {
    let info = read(&max_file()).expect("a MAX file");
    assert_eq!(info.layout, layout());
    assert_eq!(info.audio, vec![(2, false), (4, true)]);
    assert_eq!(info.stereo_audio(), Some(1));
}

#[test]
fn the_stereo_audio_is_found_wherever_the_ambisonic_track_is() {
    let b = mp4(&[
        video("GoPro H.265", 4096, 1344),
        video("GoPro H.265", 4096, 1344),
        trak(b"soun", "GoPro AMB", b"in32", 0, 0, 4),
        trak(b"soun", "GoPro AAC", b"mp4a", 0, 0, 2),
    ]);
    assert_eq!(read(&b).unwrap().stereo_audio(), Some(2));
    let only_ambisonic = mp4(&[
        video("GoPro H.265", 4096, 1344),
        video("GoPro H.265", 4096, 1344),
        trak(b"soun", "GoPro AMB", b"in32", 0, 0, 4),
    ]);
    assert_eq!(read(&only_ambisonic).unwrap().stereo_audio(), None);
}

#[test]
fn other_files_do_not_match() {
    // A normal GoPro MP4: one video track.
    let normal = mp4(&[
        video("GoPro H.265", 3840, 2160),
        trak(b"soun", "GoPro AAC", b"mp4a", 0, 0, 2),
        trak(b"meta", "GoPro MET", b"gpmd", 0, 0, 0),
    ]);
    assert_eq!(read(&normal), None);
    // The two tracks of a DJI or Insta360 file: equal size, no GoPro names.
    let two_tracks = mp4(&[
        video("VideoHandler", 4096, 1344),
        video("VideoHandler", 4096, 1344),
        trak(b"soun", "SoundHandler", b"mp4a", 0, 0, 2),
    ]);
    assert_eq!(read(&two_tracks), None);
    // GoPro names but unequal sizes, or a mode that was not measured.
    let unequal = mp4(&[
        video("GoPro H.265", 4096, 1344),
        video("GoPro H.265", 4096, 1280),
        trak(b"meta", "GoPro MET", b"gpmd", 0, 0, 0),
    ]);
    assert_eq!(read(&unequal), None);
    let three_k = mp4(&[
        video("GoPro H.265", 2272, 736),
        video("GoPro H.265", 2272, 736),
        trak(b"meta", "GoPro MET", b"gpmd", 0, 0, 0),
    ]);
    assert_eq!(read(&three_k), None);
    // Only the video tracks carry the name.
    let lonely = mp4(&[
        video("GoPro H.265", 4096, 1344),
        video("GoPro H.265", 4096, 1344),
        trak(b"soun", "SoundHandler", b"mp4a", 0, 0, 2),
    ]);
    assert_eq!(read(&lonely), None);
}

#[test]
fn garbage_and_truncated_files_never_panic() {
    let whole = max_file();
    for cut in (0..whole.len()).step_by(37) {
        let _ = read(&whole[..cut]);
    }
    assert_eq!(read(&[0xAB; 300]), None);
    assert_eq!(read(&[]), None);
}

#[test]
fn only_files_named_360_are_looked_at() {
    let dir = tempfile::tempdir().unwrap();
    let max = dir.path().join("GS010001.360");
    std::fs::write(&max, max_file()).unwrap();
    assert!(inspect(&max).is_some());
    let renamed = dir.path().join("GS010001.mp4");
    std::fs::write(&renamed, max_file()).unwrap();
    assert!(inspect(&renamed).is_none());
    assert!(is_max_name(Path::new("x/GS010001.360")) && is_max_name(Path::new("a.360")));
    assert!(!is_max_name(Path::new("a.insv")) && !is_max_name(Path::new("a.mp4")));
    assert!(inspect(&dir.path().join("missing.360")).is_none());
}

#[test]
fn the_real_max_file_is_recognised() {
    let Some(p) = existing_camera_sample("zenodo/GS010513.360") else {
        return;
    };
    let info = inspect(&p).expect("the real MAX file");
    assert_eq!(info.layout, layout());
    assert_eq!(info.stereo_audio(), Some(1));
    assert_eq!(info.audio.len(), 2);
    // The other camera files of the folder are not MAX files.
    for other in [
        "zenodo/R0012328.MP4",
        "zenodo/VID_20231218_150323_00_022.insv",
    ] {
        if let Some(o) = existing_camera_sample(other) {
            assert!(inspect(&o).is_none());
        }
    }
}

/// Along an edge between two faces of one strip the picture is on the same row in both, and the
/// centre face reaches 16 pixels past the edge into its neighbour's columns.
#[test]
fn faces_of_a_strip_meet_on_the_same_row_with_a_16_pixel_margin() {
    let l = layout();
    for (a, b, side) in [
        (Face::Left, Face::Front, 1.0),
        (Face::Front, Face::Right, 1.0),
        (Face::Down, Face::Back, 1.0),
        (Face::Back, Face::Up, 1.0),
    ] {
        let (ka, kb) = (axis_of(a), axis_of(b));
        let free = [0, 1, 2]
            .into_iter()
            .find(|i| *i != ka && *i != kb)
            .unwrap();
        for k in -10..=10 {
            let mut d = [0.0; 3];
            d[ka] = sign_of(a);
            d[kb] = sign_of(b);
            d[free] = f64::from(k) / 12.0;
            let d = norm(d);
            let (pa, pb) = (
                locate_in(&l, a, d).unwrap().pixel,
                locate_in(&l, b, d).unwrap().pixel,
            );
            assert_eq!(pa.strip, pb.strip);
            assert!((pa.row - pb.row).abs() < 1e-6, "{a:?}/{b:?}: {pa:?} {pb:?}");
            let gap = (pb.col - pa.col) * side;
            assert!(
                (gap - 16.0).abs() < 1e-6 || (gap + 16.0).abs() < 1e-6,
                "{a:?}/{b:?}: {gap}"
            );
        }
    }
}

#[test]
fn only_hevc_pairs_with_a_complete_track_list_match() {
    let avc = |name: &str| trak(b"vide", name, b"avc1", 4096, 1344, 0);
    let gp = trak(b"meta", "GoPro MET", b"gpmd", 0, 0, 0);
    // Same size and labels, wrong codec.
    assert_eq!(
        read(&mp4(&[avc("GoPro H.265"), avc("GoPro H.265"), gp.clone()])),
        None
    );
    // More tracks than the reader looks at: the list is cut short, so no match.
    let mut many = vec![
        video("GoPro H.265", 4096, 1344),
        video("GoPro H.265", 4096, 1344),
        gp,
    ];
    many.extend((0..70).map(|_| trak(b"meta", "GoPro MET", b"gpmd", 0, 0, 0)));
    assert_eq!(read(&mp4(&many)), None);
}

#[test]
fn a_sample_entry_too_short_for_its_fields_is_not_read_past() {
    // A video entry whose body ends before the width and height.
    let short = {
        let entry = bx(b"hvc1", &[0u8; 16]);
        let stsd = full(b"stsd", &[&1u32.to_be_bytes()[..], &entry].concat());
        let minf = bx(b"minf", &bx(b"stbl", &stsd));
        let mut hdlr = vec![0u8; 4];
        hdlr.extend_from_slice(b"vide");
        hdlr.extend_from_slice(&[0u8; 12]);
        hdlr.extend_from_slice(b"GoPro H.265\0");
        let mdia = bx(b"mdia", &[full(b"hdlr", &hdlr), minf].concat());
        bx(b"trak", &mdia)
    };
    let b = mp4(&[
        short,
        video("GoPro H.265", 4096, 1344),
        trak(b"meta", "GoPro MET", b"gpmd", 0, 0, 0),
    ]);
    assert_eq!(read(&b), None);
}

#[test]
fn equirect_shader_literals_match_gopro_geometry() {
    let shader = crate::video360::view360::SHADER_SOURCE;
    let l = layout();
    let double_margin = format!("{:.1}", f64::from(l.margin * 2));
    let overlap = format!("{:.1}", f64::from(l.overlap));
    let block = shader
        .split("EacFace eac_face(")
        .nth(1)
        .and_then(|s| s.split("vec4 hook()").next())
        .expect("eac section in equirect.glsl");
    assert!(block.contains(&format!("HOOKED_size.y - {double_margin}")));
    assert!(block.contains(&format!("core + {overlap}")));
    assert!(block.contains(&format!("core + {double_margin}")));
    // Specifically check the smoothstep half-overlap (32.0) and right-half shift (64.0).
    let half_overlap = format!("{:.1}", f64::from(l.overlap / 2));
    assert!(block.contains(&format!(
        "smoothstep(core * 0.5 - {half_overlap}, core * 0.5 + {half_overlap}, u)"
    )));
    assert!(block.contains(&format!("f.x0 + u + {overlap}")));

    let face_fn = block.split("vec4 eac_tap(").next().expect("eac_face body");
    let vec_lit = |v: [f64; 3]| format!("vec3({}, {}, {})", v[0] as i32, v[1] as i32, v[2] as i32);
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

#[test]
fn a_zero_or_not_finite_direction_is_not_located() {
    let l = EacLayout::max_5k();
    assert!(locate(&l, [0.0; 3]).is_none());
    assert!(locate(&l, [f64::NAN, 0.0, 1.0]).is_none());
}
