use super::common::*;
use crate::image::edit::{
    Adjustments, Chain, ColorSpace, Geometry, PixelBuf, Samples, output_size,
};

/// A 3 x 2 picture whose six pixels are all different.
fn marked() -> PixelBuf {
    let data: Vec<u8> = (0..6u8)
        .flat_map(|i| [i * 10, i * 10 + 1, i * 10 + 2])
        .collect();
    PixelBuf::new(3, 2, 3, Samples::Eight(data)).unwrap()
}

/// Pixels as rows of ids, turned a quarter clockwise.
fn turn(rows: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let (h, w) = (rows.len(), rows[0].len());
    (0..w)
        .map(|y| (0..h).map(|x| rows[h - 1 - x][y]).collect())
        .collect()
}

fn rows_of(picture: &PixelBuf) -> Vec<Vec<u8>> {
    let Samples::Eight(data) = picture.samples() else {
        unreachable!()
    };
    (0..picture.height() as usize)
        .map(|y| {
            (0..picture.width() as usize)
                .map(|x| data[(y * picture.width() as usize + x) * 3] / 10)
                .collect()
        })
        .collect()
}

#[test]
fn the_eight_turns_and_mirrors_match_a_plain_construction() {
    let source = marked();
    for turns in 0..4u8 {
        for mirror in [false, true] {
            let mut expected = rows_of(&source);
            for _ in 0..turns {
                expected = turn(&expected);
            }
            if mirror {
                expected.iter_mut().for_each(|row| row.reverse());
            }
            let a = Adjustments {
                turns,
                mirror,
                ..Adjustments::default()
            };
            let chain = Chain::new(&a, &ColorSpace::srgb(), (3, 2));
            let out = chain.render(&source, &running()).unwrap();
            assert_eq!(rows_of(&out), expected, "turns {turns} mirror {mirror}");
            // Every source pixel is used once.
            let g = Geometry::new(&a, 3, 2);
            let (w, h) = g.size();
            let mut seen = vec![0; 6];
            for y in 0..h {
                for x in 0..w {
                    let (fx, fy) = g.source_position(x, y);
                    seen[fy as usize * 3 + fx as usize] += 1;
                }
            }
            assert_eq!(seen, vec![1; 6]);
        }
    }
}

#[test]
fn a_crop_cuts_whole_pixels_at_the_edges() {
    let source = noise8(40, 30, 3, 4);
    let Samples::Eight(data) = source.samples().clone() else {
        unreachable!()
    };
    for (a, x0, y0, w, h) in [
        (cropped(0.0, 0.0, 0.5, 0.5), 0, 0, 20, 15),
        (cropped(0.5, 0.5, 0.5, 0.5), 20, 15, 20, 15),
        (cropped(0.999, 0.999, 0.001, 0.001), 39, 29, 1, 1),
        (cropped(0.0, 0.0, 0.001, 1.0), 0, 0, 1, 30),
    ] {
        let chain = Chain::new(&a, &ColorSpace::srgb(), (40, 30));
        assert_eq!(chain.output_size(), (w, h));
        assert_eq!(output_size(&a, 40, 30), (w, h));
        let out = chain.render(&source, &running()).unwrap();
        let Samples::Eight(got) = out.samples() else {
            unreachable!()
        };
        for y in 0..h as usize {
            for x in 0..w as usize {
                let s = ((y0 + y) * 40 + x0 + x) * 3;
                assert_eq!(got[(y * w as usize + x) * 3], data[s]);
            }
        }
    }
}

#[test]
fn a_crop_applies_to_the_turned_picture() {
    // Turned a quarter, the 40 x 30 picture is 30 x 40: half the width is 15.
    let a = Adjustments {
        turns: 1,
        ..cropped(0.0, 0.0, 0.5, 1.0)
    };
    assert_eq!(output_size(&a, 40, 30), (15, 40));
}

#[test]
fn tiny_and_thin_pictures_work_in_every_combination() {
    for (w, h) in [(1u32, 1u32), (1, 1000), (1000, 1), (2, 1), (1, 3)] {
        let source = noise8(w, h, 4, 8);
        for turns in 0..4u8 {
            for mirror in [false, true] {
                for straighten in [0.0, 12.0, -45.0] {
                    let a = Adjustments {
                        turns,
                        mirror,
                        straighten,
                        ..everything()
                    };
                    let chain = Chain::new(&a, &ColorSpace::srgb(), (w, h));
                    let out = chain.render(&source, &running()).unwrap();
                    let (ow, oh) = chain.output_size();
                    assert!(ow >= 1 && oh >= 1);
                    assert_eq!((out.width(), out.height()), (ow, oh));
                    assert_eq!(ow * oh, w * h);
                }
            }
        }
    }
}

#[test]
fn straightening_turns_the_picture_clockwise() {
    let a = Adjustments {
        straighten: 20.0,
        ..Adjustments::default()
    };
    let g = Geometry::new(&a, 1000, 800);
    let (cx, cy) = (500.0, 400.0);
    let (sin, cos) = 20f64.to_radians().sin_cos();
    // The point 300 to the right of the centre moves down on screen: the output pixel found there
    // shows the source point on the horizontal axis.
    let (ox, oy) = (cx + 300.0 * cos, cy + 300.0 * sin);
    let (fx, fy) = g.source_position(ox as u32, oy as u32);
    assert!(
        (fx - (cx + 300.0)).abs() < 1.5 && (fy - cy).abs() < 1.5,
        "{fx} {fy}"
    );
    assert!(!g.is_lossless());
}

#[test]
fn straightening_keeps_flat_colour_and_marks_empty_corners_transparent() {
    let data: Vec<u8> = (0..60 * 40).flat_map(|_| [90, 120, 200, 255]).collect();
    let source = PixelBuf::new(60, 40, 4, Samples::Eight(data)).unwrap();
    let a = Adjustments {
        straighten: 30.0,
        ..Adjustments::default()
    };
    let chain = Chain::new(&a, &ColorSpace::srgb(), (60, 40));
    let out = chain.render(&source, &running()).unwrap();
    let Samples::Eight(got) = out.samples() else {
        unreachable!()
    };
    let at = |x: usize, y: usize| &got[(y * 60 + x) * 4..(y * 60 + x) * 4 + 4];
    assert_eq!(at(30, 20), &[90, 120, 200, 255]);
    assert_eq!(at(0, 0)[3], 0);
}
