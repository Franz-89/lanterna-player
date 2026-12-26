//! The parts as the app paints them and as a screen reader hears them.

use super::actions::choice;
use super::layout::slider_track;
use super::pointer::Held;
use super::sliders::Slider;
use super::{EditIcon, EditPanel, Page, PartId, PartKind, PartView, SliderRange};
use crate::controls::Rect;
use crate::image::edit::output_size;
use crate::panels::text::fill;
use crate::theme::SETTINGS_W;

/// The name of the text of a part, apart from the ones that depend on the moment.
const fn name_id(id: PartId) -> &'static str {
    match id {
        PartId::Title => "edit_picture",
        PartId::Close => "pip_close",
        PartId::TabCrop => "edit_tab_crop",
        PartId::TabLight => "edit_tab_light",
        PartId::TabColor => "edit_tab_color",
        PartId::TabCurves => "edit_tab_curves",
        PartId::TabEffects => "edit_tab_effects",
        PartId::CropFrame => "edit_crop_frame",
        PartId::ShapeLabel => "edit_shape",
        PartId::ShapeFree => "edit_shape_free",
        PartId::ShapeOriginal => "edit_shape_original",
        PartId::Landscape => "edit_shape_landscape",
        PartId::Portrait => "edit_shape_portrait",
        PartId::Straighten => "edit_straighten",
        PartId::TurnLeft => "rotate_counterclockwise",
        PartId::TurnRight => "rotate_clockwise",
        PartId::Mirror => "edit_mirror",
        PartId::Enhance => "edit_enhance",
        PartId::Exposure => "image_info_exposure",
        PartId::Contrast => "edit_contrast",
        PartId::Highlights => "edit_highlights",
        PartId::Shadows => "edit_shadows",
        PartId::AutoWhite => "edit_auto_white",
        PartId::PickGray => "edit_pick_gray",
        PartId::Temperature => "edit_temperature",
        PartId::Tint => "edit_tint",
        PartId::Saturation => "edit_saturation",
        PartId::ChannelAll => "edit_channel_all",
        PartId::ChannelRed => "edit_channel_red",
        PartId::ChannelGreen => "edit_channel_green",
        PartId::ChannelBlue => "edit_channel_blue",
        PartId::Graph => "edit_curve",
        PartId::RemovePoint => "edit_remove_point",
        PartId::ResetCurve => "edit_reset_curve",
        PartId::LevelsLabel => "edit_levels",
        PartId::Black => "edit_black",
        PartId::Midtones => "edit_midtones",
        PartId::White => "edit_white",
        PartId::EffectNone => "edit_effect_none",
        PartId::EffectBlackWhite => "edit_effect_black_white",
        PartId::EffectSepia => "edit_effect_sepia",
        PartId::EffectWarm => "edit_effect_warm",
        PartId::EffectCool => "edit_effect_cool",
        PartId::EffectVintage => "edit_effect_vintage",
        PartId::EffectAmount => "edit_effect_amount",
        PartId::Vignette => "edit_vignette",
        PartId::Undo => "skip_undo",
        PartId::Redo => "edit_redo",
        PartId::Reset => "edit_reset",
        PartId::Compare => "edit_compare",
        PartId::SaveCopy | PartId::PageSaveCopy => "edit_save_copy",
        PartId::Overwrite | PartId::PageOverwrite => "edit_overwrite",
        PartId::Saving => "edit_saving",
        PartId::CancelSave | PartId::PageBack => "setup_cancel",
        PartId::PageDiscard => "edit_discard",
        // Numbers, the same in every language, and the wrapped texts.
        PartId::ShapeSquare
        | PartId::ShapeFourThree
        | PartId::ShapeThreeTwo
        | PartId::ShapeSixteenNine
        | PartId::PickGrayHint
        | PartId::Refusal
        | PartId::Message
        | PartId::PageText
        | PartId::Losses => "",
    }
}

const fn icon(id: PartId) -> Option<EditIcon> {
    Some(match id {
        PartId::TurnLeft => EditIcon::TurnLeft,
        PartId::TurnRight => EditIcon::TurnRight,
        PartId::Mirror => EditIcon::Mirror,
        PartId::Undo => EditIcon::Undo,
        PartId::Redo => EditIcon::Redo,
        PartId::Reset => EditIcon::Reset,
        PartId::Compare => EditIcon::Compare,
        _ => return None,
    })
}

/// A text that a screen reader reads aloud, with the part it is on.
pub type Spoken = (PartId, String);

/// The texts of `after` that were not in `before` or whose text changed, in the order of `after`.
pub fn newly_spoken(before: &[Spoken], after: &[Spoken]) -> Vec<String> {
    after
        .iter()
        .filter(|(id, name)| {
            before
                .iter()
                .find(|(was, _)| was == id)
                .is_none_or(|(_, was)| was != name)
        })
        .map(|(_, name)| name.clone())
        .collect()
}

impl EditPanel {
    /// The parts a screen reader reads aloud when they come or change ([`PartId::is_spoken`]), as they are now.
    pub fn spoken(&self) -> Vec<Spoken> {
        self.parts()
            .into_iter()
            .filter(|part| part.id.is_spoken())
            .map(|part| (part.id, part.name))
            .collect()
    }

    /// The parts as they are now, in the order of the Tab key: all there is to paint, and to tell a screen reader.
    pub fn parts(&self) -> Vec<PartView> {
        let layout = self.layout();
        let whole = Rect::new(0.0, 0.0, SETTINGS_W, self.height);
        layout
            .places
            .iter()
            .map(|place| PartView {
                id: place.id,
                rect: place.rect,
                clip: if place.scrolled {
                    layout.viewport
                } else {
                    whole
                },
                kind: self.kind(place.id, place.rect),
                name: self.name(place.id),
                value: self.value(place.id),
                enabled: self.enabled(place.id),
                focused: self.focus == place.id,
                hovered: self.hover == Some(place.id),
                pressed: self.pressed(place.id),
            })
            .collect()
    }

    fn kind(&self, id: PartId, rect: Rect) -> PartKind {
        if let Some(slider) = Slider::of(id) {
            let scale = slider.scale();
            let value = slider.get(&self.state.adjustments);
            return PartKind::Slider {
                fraction: scale.fraction(value) as f32,
                origin: scale.origin() as f32,
                track: slider_track(rect),
                range: SliderRange {
                    value,
                    min: scale.min,
                    max: scale.max,
                    step: scale.step,
                    page: scale.page,
                },
            };
        }
        let selected = choice(id).is_some_and(|choice| self.chosen(choice));
        let tab = |icon| PartKind::Tab { selected, icon };
        match id {
            PartId::Title => PartKind::Title,
            PartId::Close => PartKind::Close,
            PartId::TabCrop => tab(EditIcon::Crop),
            PartId::TabLight => tab(EditIcon::Light),
            PartId::TabColor => tab(EditIcon::Color),
            PartId::TabCurves => tab(EditIcon::Curves),
            PartId::TabEffects => tab(EditIcon::Effects),
            PartId::ShapeLabel | PartId::LevelsLabel | PartId::Saving => PartKind::Label,
            PartId::PickGrayHint
            | PartId::Refusal
            | PartId::Message
            | PartId::PageText
            | PartId::Losses => PartKind::Note,
            PartId::PickGray => PartKind::Toggle {
                on: self.picking,
                icon: None,
            },
            PartId::Compare => PartKind::Toggle {
                on: self.state.comparing,
                icon: icon(id),
            },
            PartId::Graph => PartKind::Graph(self.graph(rect)),
            _ if choice(id).is_some() => PartKind::Segment { selected },
            _ => PartKind::Button {
                primary: matches!(id, PartId::SaveCopy | PartId::PageSaveCopy),
                icon: icon(id),
            },
        }
    }

    pub(super) fn name(&self, id: PartId) -> String {
        let text = match (id, self.page) {
            (PartId::ShapeSquare, _) => "1:1",
            (PartId::ShapeFourThree, _) => "4:3",
            (PartId::ShapeThreeTwo, _) => "3:2",
            (PartId::ShapeSixteenNine, _) => "16:9",
            (PartId::Title, Some(Page::Overwrite)) => (self.texts.text)("edit_overwrite_title"),
            (PartId::Title, Some(Page::Close)) => (self.texts.text)("edit_unsaved_title"),
            (PartId::PageSaveCopy, Some(Page::Overwrite)) => {
                (self.texts.text)("edit_save_copy_instead")
            }
            (PartId::PageBack, Some(Page::Close)) => (self.texts.text)("edit_keep_editing"),
            _ => match self.note(id) {
                Some(note) => &note.text,
                None => match name_id(id) {
                    "" => "",
                    name => (self.texts.text)(name),
                },
            },
        };
        text.to_owned()
    }

    pub(super) fn value(&self, id: PartId) -> String {
        let text = &self.texts.text;
        let a = &self.state.adjustments;
        if let Some(slider) = Slider::of(id) {
            return slider.text(slider.get(a), text);
        }
        match id {
            PartId::CropFrame => {
                let (width, height) = output_size(a, self.source.0, self.source.1);
                format!("{width} \u{d7} {height}")
            }
            PartId::Graph => {
                let points = &self.curve(self.channel).points;
                let count = points.len().to_string();
                let Some((i, (x, y))) = self.point.and_then(|i| Some((i, *points.get(i)?))) else {
                    return fill(text, "edit_curve_points", &[("count", &count)]);
                };
                let level = |v: f32| (v * 255.0).round().to_string();
                fill(
                    text,
                    "edit_curve_point",
                    &[
                        ("number", &(i + 1).to_string()),
                        ("count", &count),
                        ("input", &level(x)),
                        ("output", &level(y)),
                    ],
                )
            }
            _ => String::new(),
        }
    }

    fn pressed(&self, id: PartId) -> bool {
        match &self.held {
            Held::Nothing | Held::Frame { .. } => false,
            Held::Part(held) => *held == id && self.hover == Some(id),
            Held::Compare => id == PartId::Compare,
            Held::Slider { id: held, .. } => *held == id,
            Held::Point { .. } => id == PartId::Graph,
        }
    }
}
