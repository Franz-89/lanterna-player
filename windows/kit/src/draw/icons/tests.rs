use super::*;

#[test]
fn every_expected_icon_exists_and_stays_within_the_24x24_box() {
    let required = [
        Icon::PlayArrow,
        Icon::Pause,
        Icon::Replay,
        Icon::SkipNext,
        Icon::SkipPrevious,
        Icon::VolumeUp,
        Icon::VolumeDown,
        Icon::VolumeOff,
        Icon::ClosedCaption,
        Icon::ClosedCaptionDisabled,
        Icon::Settings,
        Icon::PictureInPictureAlt,
        Icon::Cast,
        Icon::CastConnected,
        Icon::Fullscreen,
        Icon::FullscreenExit,
        Icon::Close,
        Icon::ChevronLeft,
        Icon::ChevronRight,
        Icon::Folder,
        Icon::Speed,
        Icon::Bedtime,
        Icon::GraphicEq,
        Icon::FormatListBulleted,
        Icon::Check,
        Icon::ZoomIn,
        Icon::ZoomOut,
        Icon::RotateRight,
        Icon::Slideshow,
        Icon::Info,
        Icon::MotionPhotosOn,
        Icon::CenterFocusStrong,
        Icon::Rotation3d,
        Icon::DeployedCode,
        Icon::Timer,
        Icon::View360,
        Icon::Edit,
        Icon::Crop,
        Icon::Exposure,
        Icon::Palette,
        Icon::ShowChart,
        Icon::FilterVintage,
        Icon::RotateLeft,
        Icon::Flip,
        Icon::Undo,
        Icon::Redo,
        Icon::RestartAlt,
        Icon::Compare,
        Icon::Transcript,
    ];
    assert_eq!(Icon::COUNT, required.len());
    for icon in Icon::ALL {
        assert!(required.contains(&icon), "{icon:?} missing from test");
        let ops = icon.ops();
        assert!(!ops.is_empty(), "{icon:?} has no ops");
        assert!(
            matches!(ops.first(), Some(PathOp::MoveTo(_, _))),
            "{icon:?} must start with MoveTo"
        );
        assert!(
            matches!(ops.last(), Some(PathOp::Close)),
            "{icon:?} must end with Close"
        );
        let in_box = |v: f32| (0.0..=24.0).contains(&v);
        for op in ops {
            match *op {
                PathOp::MoveTo(x, y) | PathOp::LineTo(x, y) => {
                    assert!(in_box(x) && in_box(y), "{icon:?}: ({x}, {y})");
                }
                PathOp::QuadTo(x1, y1, x2, y2) => {
                    assert!(
                        in_box(x1) && in_box(y1) && in_box(x2) && in_box(y2),
                        "{icon:?}: ({x1}, {y1}, {x2}, {y2})"
                    );
                }
                PathOp::CubicTo(x1, y1, x2, y2, x3, y3) => {
                    assert!(
                        in_box(x1)
                            && in_box(y1)
                            && in_box(x2)
                            && in_box(y2)
                            && in_box(x3)
                            && in_box(y3),
                        "{icon:?}: ({x1}, {y1}, {x2}, {y2}, {x3}, {y3})"
                    );
                }
                PathOp::Close => {}
            }
        }
    }
}
