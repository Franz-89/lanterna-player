//! Panorama pictures against the real libmpv: which ones open as a sphere by themselves, what "On"
//! does to the others, and that zoom and pan are back with the next flat picture.

use std::path::{Path, PathBuf};

use crate::common::mpv::run_mpv;
use crate::support::*;
use lanterna_core::{
    ImageViewState, MediaInfo, MediaKind, Projection, ProjectionKind, ProjectionOverride,
    ProjectionSource, StereoLayout,
};

const ON: Option<ProjectionOverride> = Some(ProjectionOverride::Equirectangular {
    stereo: StereoLayout::Mono,
});

/// A small valid JPEG of `w` x `h` pixels, with `xmp` as its XMP packet when there is one.
fn jpeg(w: u32, h: u32, xmp: Option<&str>) -> Vec<u8> {
    let mut plain = Vec::new();
    let pixels = vec![120u8; (w * h * 3) as usize];
    ::image::codecs::jpeg::JpegEncoder::new(&mut plain)
        .encode(&pixels, w, h, ::image::ExtendedColorType::Rgb8)
        .expect("encode");
    let Some(xmp) = xmp else { return plain };
    let payload = [&b"http://ns.adobe.com/xap/1.0/\0"[..], xmp.as_bytes()].concat();
    let mut segment = vec![0xFF, 0xE1];
    segment.extend_from_slice(&(payload.len() as u16 + 2).to_be_bytes());
    segment.extend_from_slice(&payload);
    // Right after the start of image.
    [&plain[..2], &segment, &plain[2..]].concat()
}

/// The XMP packet of a panorama, cropped to `cropped` pixels out of `full`, from `left`/`top`.
fn gpano(full: (u32, u32), cropped: (u32, u32), left: u32, top: u32) -> String {
    format!(
        "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\
         <rdf:Description rdf:about=\"\" xmlns:GPano=\"http://ns.google.com/photos/1.0/panorama/\" \
         GPano:ProjectionType=\"equirectangular\" GPano:FullPanoWidthPixels=\"{}\" GPano:FullPanoHeightPixels=\"{}\" \
         GPano:CroppedAreaImageWidthPixels=\"{}\" GPano:CroppedAreaImageHeightPixels=\"{}\" \
         GPano:CroppedAreaLeftPixels=\"{left}\" GPano:CroppedAreaTopPixels=\"{top}\"/></rdf:RDF></x:xmpmeta>",
        full.0, full.1, cropped.0, cropped.1
    )
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn open(f: &Fixture, path: &Path) -> MediaInfo {
    let before = f.rec.loaded.lock().unwrap().len();
    f.player.open(path).unwrap();
    wait_for(20, "file loaded", || {
        f.rec.loaded.lock().unwrap().len() > before
    });
    f.rec.loaded.lock().unwrap().last().unwrap().clone()
}

fn fitted(state: Option<ImageViewState>) -> bool {
    state.is_some_and(|v| v.fit && (v.scale - 1.0).abs() < 1e-6 && !v.pannable)
}

#[test]
fn a_picture_that_covers_the_sphere_opens_in_the_360_view() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        // The camera was pitched up 10 degrees and the first view looks 30 degrees to the right.
        let xmp = gpano((128, 64), (128, 64), 0, 0).replace(
            "/></rdf",
            " GPano:PosePitchDegrees=\"10\" GPano:InitialViewHeadingDegrees=\"30\"/></rdf",
        );
        let pano = write(dir.path(), "pano.jpg", &jpeg(128, 64, Some(&xmp)));
        let f = start(&dll, |_| {});
        let info = open(&f, &pano);
        assert_eq!(info.kind, MediaKind::Image);
        let p = info.projection;
        assert_eq!(p.kind, ProjectionKind::Equirectangular);
        assert_eq!(p.source, ProjectionSource::Metadata);
        assert!(p.can_level() && p.covers_sphere());
        assert_eq!(f.player.projection(), p);
        // A sphere has no zoom and pan of a photo, and its first view is the one the file asks for.
        assert_eq!(f.player.image_view(), None);
        assert_eq!(f.player.view().yaw, 30.0);
        // The pose reaches the shader through the levelling, and the place of the picture with it.
        wait_for(5, "options pushed", || {
            let o = f
                .player
                .mpv_property("glsl-shader-opts")
                .unwrap_or_default();
            o.contains("eq_off_h=0.0000") && !o.contains("eq_lv_11=1.000000")
        });
        f.player.shutdown();
    });
}

#[test]
fn a_narrower_panorama_opens_flat_and_turns_on_with_its_own_coverage() {
    run_mpv(90, |dll| {
        let dir = tempfile::tempdir().unwrap();
        // Half the sphere across, off the middle: 180 degrees wide, centred 45 degrees to the right.
        let xmp = gpano((256, 128), (128, 64), 96, 32);
        let half = write(dir.path(), "half.jpg", &jpeg(128, 64, Some(&xmp)));
        let flat = write(dir.path(), "flat.jpg", &jpeg(64, 48, None));
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(640.0, 480.0);

        let info = open(&f, &half);
        assert_eq!(info.projection.kind, ProjectionKind::Flat);
        assert_eq!(f.player.projection(), Projection::flat());
        assert!(fitted(f.player.image_view()), "a photo with zoom and pan");
        f.player.zoom_image(2.0, None).unwrap();
        assert!(!f.player.image_view().unwrap().fit);

        // "On" is what the file says: its coverage, its place and a view of its middle.
        f.player.set_projection(ON).unwrap();
        let on = f.player.projection();
        assert_eq!(on.kind, ProjectionKind::Equirectangular);
        assert_eq!((on.coverage_h, on.coverage_v), (180.0, 90.0));
        assert_eq!((on.center_h, on.center_v), (45.0, 0.0));
        assert_eq!(f.player.image_view(), None);
        assert_eq!(f.player.view().yaw, 45.0);
        wait_for(5, "place pushed", || {
            f.player
                .mpv_property("glsl-shader-opts")
                .unwrap_or_default()
                .contains("eq_off_h=45.0000")
        });

        // Off gives the picture back, fitted, with nothing left of the zoom before.
        f.player
            .set_projection(Some(ProjectionOverride::Flat))
            .unwrap();
        assert!(fitted(f.player.image_view()));
        f.player.set_projection(None).unwrap();
        assert!(fitted(f.player.image_view()));

        // On again, then the next picture, flat: zoom and pan work, and no option of the sphere
        // is left behind.
        f.player.set_projection(ON).unwrap();
        assert_eq!(f.player.image_view(), None);
        let info = open(&f, &flat);
        assert_eq!(info.projection.kind, ProjectionKind::Flat);
        assert!(fitted(f.player.image_view()));
        wait_for(5, "options back", || {
            f.player.mpv_property("keepaspect").ok().as_deref() == Some("yes")
        });
        f.player.zoom_image(4.0, None).unwrap();
        let v = f.player.image_view().unwrap();
        assert!(!v.fit && v.scale > 1.0);
        f.player.reset_image_view().unwrap();
        assert!(fitted(f.player.image_view()));
        // The choice did not follow to the next file.
        assert_eq!(f.player.projection(), Projection::flat());
        f.player.shutdown();
    });
}

#[test]
fn a_picture_without_metadata_turns_on_as_a_whole_sphere() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let plain = write(dir.path(), "plain.jpg", &jpeg(64, 32, None));
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(640.0, 480.0);
        let info = open(&f, &plain);
        assert_eq!(info.projection.kind, ProjectionKind::Flat);
        f.player.set_projection(ON).unwrap();
        let p = f.player.projection();
        assert_eq!(
            (p.kind, p.coverage_h, p.coverage_v, p.center_h, p.level),
            (ProjectionKind::Equirectangular, 360.0, 180.0, 0.0, None)
        );
        assert_eq!(f.player.image_view(), None);
        f.player.shutdown();
    });
}

#[test]
fn an_insp_photo_opens_as_two_fisheye_circles() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let photo = write(
            dir.path(),
            "IMG_20240101_000000_00_001.insp",
            &jpeg(128, 64, None),
        );
        let square = write(dir.path(), "IMG_2.insp", &jpeg(64, 64, None));
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(640.0, 480.0);
        let info = open(&f, &photo);
        // A JPEG under another name: mpv reads it, and it is no Insta360 video (no twin file, no
        // preview, no second video track).
        assert_eq!(info.kind, MediaKind::Image);
        assert_eq!(info.projection.kind, ProjectionKind::DualFisheye);
        assert!(
            !info.insta360_missing_twin && !info.insta360_missing_lens && !info.insta360_preview
        );
        assert_eq!(f.player.image_view(), None);
        // Not shaped like two circles: an ordinary picture.
        let info = open(&f, &square);
        assert_eq!(info.projection.kind, ProjectionKind::Flat);
        assert!(fitted(f.player.image_view()));
        f.player.shutdown();
    });
}
