use super::*;

fn time(anchor_x: f32) -> TooltipContent {
    TooltipContent {
        anchor_x,
        above_y: 640.0,
        free_w: 1000.0,
        text_w: 27.3,
        chapter_w: None,
        picture: None,
    }
}

#[test]
fn it_sits_above_the_bar_centred_on_the_pointer_and_inside_the_window() {
    let body = time(500.0).layout().body;
    assert_eq!(body, Rect::new(470.0, 594.0, 60.0, 32.0));
    assert_eq!(time(0.0).layout().body.x, 8.0);
    assert_eq!(time(1000.0).layout().body.right(), 992.0);
    // A window narrower than the tooltip keeps its left end.
    let narrow = TooltipContent {
        free_w: 40.0,
        ..time(20.0)
    };
    assert_eq!(narrow.layout().body.x, 8.0);
}

#[test]
fn the_picture_keeps_its_shape_and_gives_way_when_there_is_no_room() {
    let with = |picture: f32, above_y: f32| TooltipContent {
        picture: Some(picture),
        above_y,
        ..time(500.0)
    };
    let wide = with(16.0 / 9.0, 640.0).layout();
    let picture = wide.picture.unwrap();
    assert_eq!((picture.w, picture.h, picture.y), (208.0, 117.0, 7.0));
    assert_eq!((wide.body.w, wide.body.h), (222.0, 7.0 + 117.0 + 32.0));
    assert_eq!(wide.text.bottom(), wide.body.h);
    let tall = with(9.0 / 16.0, 640.0).layout().picture.unwrap();
    assert_eq!(tall.h, TOOLTIP_THUMB_MAX_H);
    assert!((tall.w / tall.h - 9.0 / 16.0).abs() < 1e-3);
    let short = with(16.0 / 9.0, 120.0).layout();
    assert!(short.picture.unwrap().h < 60.0 && short.body.y >= EDGE);
    assert_eq!(with(16.0 / 9.0, 61.0).layout().picture, None);
    assert_eq!(with(f32::NAN, 640.0).layout(), wide);
}

#[test]
fn the_chapter_is_a_line_between_the_picture_and_the_time() {
    let content = TooltipContent {
        chapter_w: Some(90.0),
        picture: Some(16.0 / 9.0),
        ..time(500.0)
    };
    let layout = content.layout();
    let (picture, chapter) = (layout.picture.unwrap(), layout.chapter.unwrap());
    assert_eq!((chapter.x, chapter.w), (picture.x, picture.w));
    assert!(picture.bottom() <= chapter.y && chapter.bottom() <= layout.text.y);
    assert!(layout.text.bottom() <= layout.body.h);
    let card = TooltipContent {
        picture: None,
        ..content
    }
    .layout();
    assert_eq!((card.body.w, card.body.h), (114.0, 50.0));
    assert!(card.chapter.unwrap().bottom() <= card.text.y);
    // A long name is cut, not followed.
    let long = TooltipContent {
        chapter_w: Some(900.0),
        picture: None,
        ..content
    };
    assert_eq!(long.layout().body.w, TOOLTIP_CAPTION_MAX_W);
}
